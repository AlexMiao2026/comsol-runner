use super::EMPTY;
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Case {
    shape: String,
    study: String,
    gpu: String,
    unknowns: u64,
    ram_gb: f64,
}

static CASES: LazyLock<Vec<Case>> = LazyLock::new(|| {
    let mut rows: Vec<Case> = csv::Reader::from_reader(include_bytes!("memory-cases.csv").as_slice())
        .deserialize()
        .collect::<Result<_, _>>()
        .expect("invalid row in memory-cases.csv");
    rows.sort_unstable_by_key(|r| r.unknowns);
    rows
});

/// GB of RAM before adding the margin, as in the agent's memory table.
#[derive(Debug, PartialEq)]
pub struct Standard {
    pub compact: f64,
    pub thin: f64,
    pub section: f64,
}

pub fn standard(kind: &str, unknowns: u64) -> Option<Standard> {
    if unknowns == 0 {
        return None;
    }
    let study = if kind == "load" { "static" } else { kind };
    let value = |shape: &str| {
        let mut rows = CASES.iter().filter(|r| r.study == study && r.shape == shape && r.gpu == "off");
        let mut low = rows.next()?;
        let mut high = rows.next()?;
        for row in rows {
            if high.unknowns >= unknowns {
                break;
            }
            low = high;
            high = row;
        }
        // Interpolate on a log scale. Outside the table use the closest pair.
        let power =
            ((high.ram_gb - EMPTY) / (low.ram_gb - EMPTY)).ln() / (high.unknowns as f64 / low.unknowns as f64).ln();
        Some(EMPTY + (high.ram_gb - EMPTY) * (unknowns as f64 / high.unknowns as f64).powf(power))
    };
    Some(Standard { compact: value("cube")?, thin: value("plate")?, section: value("section")? })
}
