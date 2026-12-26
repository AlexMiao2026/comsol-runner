//! A compact, page-independent view of the computers and the last 15 minutes.
use super::System;
use comsolq_shared::State;
use serde::Serialize;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Sidebar {
    pub computers: Vec<SideComputer>,
    pub recording: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct SideComputer {
    pub id: String,
    pub name: String,
    pub system: System,
    pub connection: String,
    pub online: bool,
    pub usage: String,
    /// One peak per ten seconds. Gaps between samples stay empty.
    pub peaks: Vec<Option<u8>>,
}

impl Sidebar {
    pub fn from_state(state: &State) -> Self {
        let recording = if state.recording.enabled {
            format!("Last 15 min · Every {} s", state.recording.interval)
        } else {
            "Recording paused".into()
        };
        let end = (state.now / 10.).floor() as i64;
        let computers = state
            .machines
            .iter()
            .map(|m| {
                let mut peaks = Vec::new();
                if let Some(samples) = state.memory_history.get(&m.id) {
                    let start = samples.partition_point(|s| s.0 < (end - 89) * 10_000);
                    if start < samples.len() {
                        peaks.resize(90, None);
                        for &(at, used, total, _) in &samples[start..] {
                            let i = at.div_euclid(10_000) - end + 89;
                            if let Some(slot) = peaks.get_mut(i as usize)
                                && total != 0
                            {
                                let percent = (f64::from(used) * 100. / f64::from(total)).round().min(100.) as u8;
                                *slot = Some(slot.unwrap_or(0).max(percent));
                            }
                        }
                    }
                }
                SideComputer {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    system: System::of(&m.system),
                    connection: if !m.online {
                        "Offline"
                    } else if m.address.is_some() {
                        "SSH"
                    } else {
                        "Local"
                    }
                    .into(),
                    online: m.online,
                    usage: m.live_ram(state.now).map_or_else(|| "—".into(), |r| format!("{:.0}%", r.fraction() * 100.)),
                    peaks,
                }
            })
            .collect();
        Self { computers, recording }
    }
}
