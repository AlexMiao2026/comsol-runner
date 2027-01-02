use comsolq_shared::settings::{Usage, Utilization};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use std::{fs, thread};
use sysinfo::{CpuRefreshKind, Disks, Gpus, MINIMUM_CPU_UPDATE_INTERVAL, MemoryRefreshKind, RefreshKind, System};

const MB: u64 = 1024 * 1024;

pub struct Computer {
    system: System,
    disks: Disks,
    cards: Option<Gpus>,
    disk_at: Instant,
    gpu_at: Instant,
    pub gpu_load: Option<Utilization>,
    pub gpu_used_mb: Option<u64>,
    pub gpu_free_mb: Option<u64>,
    pub cores: u32,
    pub core_groups: Vec<comsolq_shared::settings::CoreGroup>,
    pub memory_mb: u32,
    /// Free and total Windows Commit, sampled alongside RAM.
    pub commit_mb: Option<(u64, u64)>,
    pub measured_at: i64,
    pub chip: String,
    /// Name and memory of the GPU, if COMSOL can use it.
    pub gpu: Option<(String, u32)>,
    pub comsol: Option<Comsol>,
}

pub struct Comsol {
    pub folder: PathBuf,
    pub version: String,
}

impl Computer {
    pub fn read() -> Result<Self, sysinfo::Error> {
        let what = RefreshKind::nothing()
            .with_cpu(CpuRefreshKind::nothing().with_usage())
            .with_memory(MemoryRefreshKind::nothing().with_ram());
        let mut system = System::new_with_specifics(what)?;
        // CPU usage needs two samples.
        thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL);
        system.refresh_cpu_usage();
        let cards = Gpus::new_with_refreshed_list().ok();
        let card = cards.as_ref().and_then(gpu);
        let used = card.as_ref().and_then(|c| c.used_memory()).map(|n| n / MB);
        let total = card.as_ref().and_then(|c| c.total_memory()).map(|n| n / MB);
        let gpu = card.and_then(|c| {
            Some((c.model()?.replace("NVIDIA ", "").replace("GeForce ", ""), u32::try_from(total?).ok()?))
        });
        let cores = u32::try_from(System::physical_core_count()?).unwrap_or(u32::MAX);
        let computer = Self {
            cores,
            core_groups: super::topology::read(cores, system.cpus().len() as u32),
            memory_mb: u32::try_from(system.total_memory() / MB).unwrap_or(u32::MAX),
            commit_mb: comsolq_engine::runs::worker::commit_mb(),
            measured_at: crate::shared::now(),
            chip: system.cpus().first().map_or(String::new(), |cpu| short(cpu.brand())),
            gpu,
            gpu_load: card.and_then(gpu_load),
            cards,
            gpu_used_mb: used,
            gpu_free_mb: total.zip(used).map(|(t, u)| t.saturating_sub(u)),
            gpu_at: Instant::now(),
            disk_at: Instant::now(),
            comsol: comsol(),
            disks: Disks::new_with_refreshed_list()?,
            system,
        };
        #[cfg(feature = "test-lab")]
        if comsolq_engine::lab::synthetic() {
            let queue = comsolq_shared::connection::home().ends_with("q");
            return Ok(Self {
                cores: 16,
                core_groups: Vec::new(),
                memory_mb: 32 * 1024,
                gpu: queue.then(|| ("Replay GPU".to_owned(), 8192)),
                cards: None,
                gpu_load: None,
                gpu_used_mb: queue.then_some(0),
                gpu_free_mb: queue.then_some(8192),
                comsol: None,
                ..computer
            });
        }
        Ok(computer)
    }

    pub fn look(&mut self) {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.commit_mb = comsolq_engine::runs::worker::commit_mb();
        self.measured_at = crate::shared::now();
        if self.disk_at.elapsed() >= Duration::from_secs(60) {
            self.disks.refresh(true);
            self.disk_at = Instant::now();
        }
        if self.gpu_at.elapsed() >= Duration::from_secs(5) {
            self.refresh_gpu();
        }
    }

    pub fn refresh_gpu(&mut self) {
        if let Some(cards) = self.cards.as_mut() {
            cards.refresh(true);
            let card = gpu(cards);
            self.gpu_load = card.and_then(gpu_load);
            self.gpu_used_mb = card.and_then(|c| c.used_memory()).map(|n| n / MB);
            self.gpu_free_mb = card
                .and_then(|c| c.total_memory())
                .zip(self.gpu_used_mb)
                .map(|(n, used)| (n / MB).saturating_sub(used));
            self.gpu_at = Instant::now();
        }
    }

    /// Of all programs together.
    pub fn in_use(&self) -> Usage {
        #[cfg(feature = "test-lab")]
        if comsolq_engine::lab::synthetic() {
            let path = comsolq_shared::connection::home().join("pressure");
            let reading = fs::read_to_string(path);
            let memory = match reading.as_deref() {
                Ok("hold") => 30.,
                Ok("freeze") => 30.75,
                Ok("stop") => 31.5,
                _ => 2.,
            };
            let cores = if reading.as_deref().ok() == Some("cpu") { 8. } else { 0. };
            return Usage { cores, memory };
        }
        Usage {
            cores: f64::from(self.system.global_cpu_usage()) / 100.0 * f64::from(self.cores),
            memory: self.system.used_memory() as f64 / MB as f64 / 1024.0,
        }
    }

    /// GB that are free on the disk with this folder, and GB that the disk has.
    pub fn disk(&self, folder: &Path) -> (f64, f64) {
        let gb = |bytes: u64| bytes as f64 / MB as f64 / 1024.0;
        self.disks
            .iter()
            .filter_map(|disk| mount_depth(folder, disk.mount_point()).map(|depth| (depth, disk)))
            .max_by_key(|(depth, _)| *depth)
            .map_or((0.0, 0.0), |(_, disk)| (gb(disk.available_space()), gb(disk.total_space())))
    }
}

#[cfg(unix)]
fn mount_depth(folder: &Path, mount: &Path) -> Option<usize> {
    folder.starts_with(mount).then(|| mount.components().count())
}

#[cfg(windows)]
fn mount_depth(folder: &Path, mount: &Path) -> Option<usize> {
    use std::path::{Component, Prefix};

    // canonicalize() returns a verbatim drive path. The disk list uses ordinary drive paths.
    fn local(path: &Path) -> Option<(u8, &Path)> {
        let mut parts = path.components();
        let Component::Prefix(prefix) = parts.next()? else { return None };
        let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else { return None };
        path.is_absolute().then_some((drive, parts.as_path()))
    }

    let (drive, folder) = local(folder)?;
    let (volume, mount) = local(mount)?;
    (drive == volume && folder.starts_with(mount)).then(|| mount.components().count())
}

/// The number for commands and the database, and the name on the pages.
pub const fn id() -> &'static str {
    if cfg!(windows) {
        "win"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

pub const fn name() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "Linux"
    }
}

pub fn system() -> String {
    let version = System::os_version().unwrap_or_default();
    let number: String = version.chars().take_while(char::is_ascii_digit).collect();
    let name = if cfg!(target_os = "macos") { "macOS" } else { name() };
    format!("{name} {number}").trim_end().into()
}

fn short(brand: &str) -> String {
    let brand = brand.replace("(R)", "").replace("(TM)", "");
    brand.split(" CPU").next().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// COMSOL's solver for the GPU needs one from NVIDIA.
fn gpu(gpus: &Gpus) -> Option<&sysinfo::Gpu> {
    let usable = gpus.iter().filter(|gpu| gpu.model().is_some_and(|name| name.contains("NVIDIA")));
    usable.max_by_key(|gpu| gpu.total_memory())
}

fn gpu_load(card: &sysinfo::Gpu) -> Option<Utilization> {
    // Windows sums simultaneous GPU engines. Keep the meter within a single device's range.
    let usage = card.usage().filter(|n| n.is_finite() && *n >= 0.)?;
    Some(Utilization { at_ms: crate::shared::now(), percent: f64::from(usage.min(100.)) })
}

/// The newest COMSOL in the folder where its installer puts it.
fn comsol() -> Option<Comsol> {
    let place = if cfg!(windows) {
        "C:\\Program Files\\COMSOL"
    } else if cfg!(target_os = "macos") {
        "/Applications"
    } else {
        "/usr/local"
    };
    let found = fs::read_dir(place).ok()?.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let number: u32 = name.strip_prefix("comsol")?.parse().ok()?;
        let folder = entry.path().join(if cfg!(target_os = "linux") { "multiphysics" } else { "Multiphysics" });
        super::paths::installation(&folder).ok().map(|version| (number, folder, version))
    });
    let (_, folder, version) = found.max()?;
    Some(Comsol { folder, version })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn canonical_job_paths_match_only_their_own_mounts() {
        let folder = Path::new(r"\\?\C:\jobs\J1");
        let root = mount_depth(folder, Path::new(r"C:\")).unwrap();
        assert!(mount_depth(folder, Path::new(r"C:\jobs")).unwrap() > root);
        assert_eq!(mount_depth(Path::new(r"C:\jobs"), Path::new(r"\\?\C:\")), Some(root));
        assert_eq!(mount_depth(folder, Path::new(r"C:\job")), None);
        for other in [r"D:\", r"C:jobs", r"\\server\share", r"\\?\UNC\server\share"] {
            assert_eq!(mount_depth(folder, Path::new(other)), None);
            assert_eq!(mount_depth(Path::new(other), Path::new(r"C:\")), None);
        }
    }

    #[test]
    fn this_computer_says_what_it_has() {
        let computer = Computer::read().unwrap();
        assert!(computer.cores > 0 && computer.memory_mb > 1024, "{} cores, {} MB", computer.cores, computer.memory_mb);
        let (free, all) = computer.disk(&std::env::home_dir().unwrap());
        assert!(free > 0.0 && free < all, "{free} of {all} GB");
        assert!(computer.in_use().memory > 0.1);
        assert!(system().ends_with(|c: char| c.is_ascii_digit()), "{}", system());
    }

    #[test]
    fn the_chip_has_a_short_name() {
        assert_eq!(short("Intel(R) Core(TM) i9-14900K"), "Intel Core i9-14900K");
        assert_eq!(short("Intel(R) Xeon(R) CPU E5-2690 v4 @ 2.60GHz"), "Intel Xeon");
        assert_eq!(short("Apple M5 Pro"), "Apple M5 Pro");
    }
}
