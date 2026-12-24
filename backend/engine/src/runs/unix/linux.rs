use super::Run;
use crate::runs::Counters;
use std::collections::BTreeSet;
use std::{fs, io};

impl Run {
    pub(in crate::runs) fn counters(&self) -> io::Result<Counters> {
        self.verify()?;
        let root = self.identity.pid;
        let mut pending = vec![root];
        let mut seen = BTreeSet::new();
        let mut ticks = 0;
        let mut pages = 0;
        let invalid = || io::Error::other("Cannot read processor time and resident memory.");
        // Read only descendants of this run. Check group membership before following each branch.
        while let Some(pid) = pending.pop() {
            if !seen.insert(pid) {
                continue;
            }
            let text = match fs::read_to_string(format!("/proc/{pid}/stat")) {
                Err(e) if e.kind() == io::ErrorKind::NotFound && pid != root => continue,
                result => result?,
            };
            let fields: Vec<_> = text.rsplit_once(')').ok_or_else(invalid)?.1.split_whitespace().collect();
            let number = |i: usize| fields.get(i).and_then(|s| s.parse::<u64>().ok()).ok_or_else(invalid);
            if number(2)? != u64::from(root) {
                continue;
            }
            ticks += number(11)? + number(12)?;
            pages += number(21)?;
            for task in fs::read_dir(format!("/proc/{pid}/task"))? {
                let children = match fs::read_to_string(task?.path().join("children")) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    result => result?,
                };
                pending.extend(children.split_whitespace().filter_map(|s| s.parse::<u32>().ok()));
            }
        }
        // SAFETY: Both sysconf keys return scalar values and take no pointers.
        let (hz, page) = unsafe { (libc::sysconf(libc::_SC_CLK_TCK), libc::sysconf(libc::_SC_PAGESIZE)) };
        if hz <= 0 || page <= 0 {
            return Err(invalid());
        }
        Ok(Counters { cpu: ticks as f64 / hz as f64, memory: pages * page as u64, ..Default::default() })
    }

    pub(in crate::runs) fn awake(&self) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "No sleep assertion on this system."))
    }
}
