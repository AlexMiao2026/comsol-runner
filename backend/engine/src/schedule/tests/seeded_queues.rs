struct Seed(u64);

impl Seed {
    fn below(&mut self, limit: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % u64::from(limit)) as u32
    }
}

#[test]
fn ten_thousand_queues_respect_limits_order_and_preview() {
    let mut seed = Seed(0xc053_0123);
    let mut count = 0;
    for case in 0..10_000 {
        let mut state = queue(4 + i64::from(seed.below(9)));
        let mut inputs = Inputs::default();
        state.machines.push(machine("mac"));
        state.machines[1].gpu = None;
        state.machines[1].system = "macOS".into();
        for m in &mut state.machines {
            m.core_limit = 2 + seed.below(23);
            m.memory_limit = 4 + seed.below(61);
            m.others = Usage { cores: f64::from(seed.below(10)), memory: f64::from(seed.below(25)) };
            m.gpu_allowed = seed.below(3) != 0;
            m.paused = seed.below(10) == 0;
            m.online = seed.below(12) != 0;
        }
        for j in &mut state.jobs {
            j.can_use_gpu = seed.below(2) == 0;
            j.set.gpu = match seed.below(6) {
                0 => Some(Gpu::On),
                1 => Some(Gpu::Off),
                _ => None,
            };
            j.priority = [Priority::Cutoff, Priority::High, Priority::Medium, Priority::Low][seed.below(4) as usize];
            j.paused = seed.below(8) == 0;
            j.set.machine = match seed.below(5) {
                0 => Some("mac".into()),
                1 => Some("win".into()),
                _ => None,
            };
            j.set.cores = (seed.below(2) == 0).then(|| 1 + seed.below(16));
            j.set.memory = (seed.below(2) == 0).then(|| 1 + seed.below(38));
            let demand = inputs.jobs.entry(j.id.clone()).or_default();
            demand.cpu.seconds = Some(f64::from(1 + seed.below(900)));
            demand.gpu.seconds = Some(f64::from(1 + seed.below(900)));
        }
        let mut earlier = state.clone();
        earlier.jobs.sort_by_key(|j| (j.priority, j.order));
        earlier.jobs.truncate(1 + seed.below(earlier.jobs.len() as u32 - 1) as usize);
        let earlier_starts = plan_with(&mut earlier, &inputs).starts;
        let due = plan_with(&mut state, &inputs).starts;
        assert!(due.starts_with(&earlier_starts), "later jobs changed earlier starts in {case}");
        assert!(state.jobs.iter().all(Job::is_waiting), "preview started a job in {case}");
        assert_eq!(state.next_up.len(), due.len(), "idle queue {case}");
        for (candidate, start) in state.next_up.iter().zip(&due) {
            assert_eq!(
                (&candidate.id, &candidate.machine, candidate.cores, candidate.memory, candidate.gpu),
                (&start.id, &start.machine, start.cores, start.memory, start.gpu),
                "idle queue {case}"
            );
        }
        for j in &earlier.jobs {
            assert_eq!(state.jobs.iter().find(|other| other.id == j.id), Some(j), "delayed in {case}");
        }
        for chosen in &due {
            let j = state.jobs.iter().find(|j| j.id == chosen.id).unwrap();
            assert_eq!((j.machine.as_ref(), j.start, j.end), (None, None, None));
            count += 1;
            let m = state.machine(&chosen.machine).unwrap();
            assert!(!j.paused && !m.paused && m.online);
            assert!(j.set.machine.as_ref().is_none_or(|id| *id == m.id));
            assert!(j.set.cores.is_none_or(|n| n == chosen.cores));
            assert!(j.set.memory.is_none_or(|n| n == chosen.memory));
            assert!(j.set.gpu.is_none_or(|g| (g == Gpu::On) == chosen.gpu));
            assert!(!chosen.gpu || (j.can_use_gpu && m.gpu_allowed && m.gpu.is_some()));
        }
        for m in &state.machines {
            let mut used = (0, 0, 0);
            for start in due.iter().filter(|s| s.machine == m.id) {
                used.0 += start.cores;
                used.1 += start.memory;
                used.2 += u32::from(start.gpu);
            }
            assert!(used.0 <= m.core_limit && f64::from(used.0) + m.others.cores <= f64::from(m.cores), "cores {case}");
            assert!(
                used.1 <= m.memory_limit && f64::from(used.1) + m.others.memory <= f64::from(m.memory),
                "RAM {case}"
            );
            assert!(used.2 <= 1, "GPU {case}");
        }
    }
    assert!(count > 20_000, "only {count} placements");
}
