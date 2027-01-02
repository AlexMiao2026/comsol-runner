use comsolq_shared::queue::HoldReason;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Resources {
    pub cores: u32,
    pub memory: u32,
    pub commit: f64,
    pub gpu: u32,
}

impl Resources {
    pub fn add(&mut self, other: Self) {
        self.cores = self.cores.saturating_add(other.cores);
        self.memory = self.memory.saturating_add(other.memory);
        self.commit += other.commit;
        self.gpu += other.gpu;
    }

    pub fn minus(self, other: Self) -> Self {
        Self {
            cores: self.cores.saturating_sub(other.cores),
            memory: self.memory.saturating_sub(other.memory),
            commit: (self.commit - other.commit).max(0.),
            gpu: self.gpu.saturating_sub(other.gpu),
        }
    }

    pub fn shortage(self, used: Self, need: Self) -> Option<HoldReason> {
        let free = self.minus(used);
        if need.gpu > free.gpu {
            Some(HoldReason::GpuBusy { required: need.gpu, available: free.gpu })
        } else if need.cores > free.cores {
            Some(HoldReason::Cores { required: need.cores, available: free.cores })
        } else if need.memory > free.memory {
            Some(HoldReason::Memory { required: need.memory, available: free.memory })
        } else if need.commit > 0. && need.commit + used.commit > self.commit {
            Some(HoldReason::Commit { required: need.commit, available: free.commit })
        } else {
            None
        }
    }
}
