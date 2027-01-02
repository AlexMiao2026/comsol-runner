use super::{Leader, Run};
use crate::runs::Counters;
use std::io;
use std::process::{Child, Command, Stdio};

// From sys/proc_info.h. The kernel can stop delivering group signals before it publishes SZOMB.
const PROC_FLAG_INEXIT: u32 = 4;

fn only_exiting(leader: &Leader, pid: i32, group: &[i32]) -> bool {
    (leader.zombie || leader.flags & PROC_FLAG_INEXIT != 0) && group == [pid]
}

impl Run {
    pub(super) fn only_exiting_leader(&self) -> io::Result<bool> {
        let leader = self.measurement_leader()?;
        Ok(only_exiting(&leader, self.identity.pid as i32, &Self::group_pids(self.identity.pid)?))
    }

    pub(super) fn group_pids(group: u32) -> io::Result<Vec<i32>> {
        let mut pids = vec![0i32; 8];
        loop {
            // SAFETY: libproc takes a byte size and returns the number of PIDs in this group.
            let count = unsafe {
                libc::proc_listpgrppids(group as i32, pids.as_mut_ptr().cast(), size_of_val(pids.as_slice()) as i32)
            };
            if count <= 0 {
                return Err(io::Error::last_os_error());
            }
            if (count as usize) < pids.len() {
                pids.truncate(count as usize);
                return Ok(pids);
            }
            if pids.len() >= 1_048_576 {
                return Err(io::Error::other("Cannot read the process group."));
            }
            pids.resize(pids.len() * 2, 0);
        }
    }

    pub(in crate::runs) fn counters(&self) -> io::Result<Counters> {
        self.verify()?;
        let group = self.identity.pid;
        let mut ticks = 0;
        let mut result = Counters::default();
        for pid in Self::group_pids(group)? {
            let mut info = std::mem::MaybeUninit::<libc::proc_taskallinfo>::uninit();
            let size = size_of_val(&info) as i32;
            // SAFETY: The bsd identity and task counters are read together into one matching buffer.
            let bytes =
                unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKALLINFO, 0, info.as_mut_ptr().cast(), size) };
            if bytes != size {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    continue;
                }
                return Err(error);
            }
            // SAFETY: libproc wrote the full task structure.
            let info = unsafe { info.assume_init() };
            if info.pbsd.pbi_pgid == group && info.pbsd.pbi_pid == pid as u32 {
                result.memory += info.ptinfo.pti_resident_size;
                ticks += info.ptinfo.pti_total_system + info.ptinfo.pti_total_user;
            }
        }
        result.cpu = cpu_seconds(ticks)?;
        Ok(result)
    }

    pub(in crate::runs) fn awake(&self) -> io::Result<Awake> {
        // If the engine crashes, the assertion also ends when caffeinate sees its parent exit.
        Command::new("/usr/bin/caffeinate")
            .args(["-i", "-w", &std::process::id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(Awake)
    }
}

fn cpu_seconds(ticks: u64) -> io::Result<f64> {
    // The Mach time base is a ratio of nanoseconds to ticks. It depends on the processor.
    #[repr(C)]
    struct Timebase {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut Timebase) -> i32;
    }
    let mut scale = Timebase { numer: 0, denom: 0 };
    // SAFETY: The output is the two writable 32-bit fields of mach_timebase_info_data_t.
    if unsafe { mach_timebase_info(&mut scale) } != 0 || scale.denom == 0 {
        return Err(io::Error::other("Cannot convert processor time to seconds."));
    }
    Ok(ticks as f64 * f64::from(scale.numer) / f64::from(scale.denom) / 1e9)
}

pub(in crate::runs) struct Awake(Child);

impl Drop for Awake {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn group_permission_error_requires_a_single_exiting_leader() {
    let mut leader = Leader { created: 1, zombie: false, frozen: false, flags: 0 };
    assert!(!only_exiting(&leader, 42, &[42]));
    leader.flags = PROC_FLAG_INEXIT;
    assert!(only_exiting(&leader, 42, &[42]));
    assert!(!only_exiting(&leader, 42, &[42, 43]));
    assert!(!only_exiting(&leader, 42, &[43]));
    leader.flags = 0;
    leader.zombie = true;
    assert!(only_exiting(&leader, 42, &[42]));
    assert!(!only_exiting(&leader, 42, &[42, 43]));
}
