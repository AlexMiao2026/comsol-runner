//! Read topology once at hardware discovery. Scheduling still counts physical cores.
use comsolq_shared::settings::CoreGroup;

pub(super) fn read(cores: u32, threads: u32) -> Vec<CoreGroup> {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(groups) = platform()
        && groups.iter().map(|g| u64::from(g.cores)).sum::<u64>() == u64::from(cores)
        && groups.iter().map(|g| u64::from(g.threads)).sum::<u64>() == u64::from(threads)
    {
        return groups;
    }
    if threads < cores || cores == 0 {
        return Vec::new();
    }
    vec![CoreGroup { name: "cores".into(), cores, threads }]
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "Win32 exposes the efficiency class and physical core of each logical CPU")]
fn platform() -> Option<Vec<CoreGroup>> {
    use std::{collections::BTreeMap, mem::size_of, ptr::null_mut};
    use windows_sys::Win32::System::SystemInformation::{
        CpuSetInformation, GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION as Info,
    };

    let mut size = 0;
    // The first call only asks for the buffer size. Each record carries its own byte length.
    unsafe { GetSystemCpuSetInformation(null_mut(), 0, &mut size, null_mut(), 0) };
    let mut buffer = vec![Info::default(); (size as usize).div_ceil(size_of::<Info>())];
    if size == 0 || unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr(), size, &mut size, null_mut(), 0) } == 0 {
        return None;
    }
    let mut offset = 0;
    let mut classes = BTreeMap::new();
    while offset < size as usize {
        if size as usize - offset < size_of::<Info>() {
            return None;
        }
        // The complete record fits in the initialized buffer. Only type CpuSetInformation has CpuSet.
        let item = unsafe { buffer.as_ptr().byte_add(offset).read_unaligned() };
        if item.Size == 0 || item.Size as usize > size as usize - offset {
            return None;
        }
        if item.Type == CpuSetInformation {
            let cpu = unsafe { item.Anonymous.CpuSet };
            let class = classes.entry(cpu.EfficiencyClass).or_insert_with(BTreeMap::new);
            *class.entry((cpu.Group, cpu.CoreIndex)).or_insert(0u32) += 1;
        }
        offset += item.Size as usize;
    }
    let count = classes.len();
    Some(
        classes
            .into_iter()
            .rev()
            .enumerate()
            .map(|(index, (level, cpus))| {
                let name = match (count, index) {
                    (1, _) => "cores".into(),
                    (2, 0) => "P-cores".into(),
                    (2, _) => "E-cores".into(),
                    _ => format!("class {level} cores"),
                };
                CoreGroup { name, cores: cpus.len() as u32, threads: cpus.values().sum() }
            })
            .collect(),
    )
}

#[cfg(target_os = "macos")]
fn platform() -> Option<Vec<CoreGroup>> {
    use std::process::Command;
    // Read all performance levels together, including chips with Super and Performance cores.
    let mut command = Command::new("/usr/sbin/sysctl");
    command.arg("hw.nperflevels");
    for i in 0..8 {
        for field in ["name", "physicalcpu", "logicalcpu"] {
            command.arg(format!("hw.perflevel{i}.{field}"));
        }
    }
    let output = command.output().ok()?;
    let data = String::from_utf8(output.stdout).ok()?;
    let field = |key: &str| data.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(": "));
    let count = field("hw.nperflevels")?.parse::<u32>().ok()?;
    (0..count)
        .map(|i| {
            let key = format!("hw.perflevel{i}.");
            let name = match field(&(key.clone() + "name"))? {
                "Performance" => "P-cores".into(),
                "Efficiency" => "E-cores".into(),
                name => format!("{name} cores"),
            };
            let cores = field(&(key.clone() + "physicalcpu"))?.parse().ok()?;
            let threads = field(&(key + "logicalcpu"))?.parse().ok()?;
            Some(CoreGroup { name, cores, threads })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn layout_matches_detected_machine_totals() {
        use sysinfo::System;
        let cores = System::physical_core_count().unwrap() as u32;
        let system =
            System::new_with_specifics(sysinfo::RefreshKind::nothing().with_cpu(sysinfo::CpuRefreshKind::everything()))
                .unwrap();
        let threads = system.cpus().len() as u32;
        let groups = super::read(cores, threads);
        assert_eq!(groups.iter().map(|g| g.cores).sum::<u32>(), cores);
        assert_eq!(groups.iter().map(|g| g.threads).sum::<u32>(), threads);
        println!("CPU groups: {groups:?}");
    }
}
