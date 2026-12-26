use comsolq_shared::{
    files::{Folder, Kind, Sizes},
    words,
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct Storage {
    pub about: String,
    pub total: String,
    pub parts: Vec<StoragePart>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "swift", derive(uniffi::Record))]
pub struct StoragePart {
    pub label: String,
    pub size: String,
    pub fraction: f64,
    pub hue: u8,
}

impl Storage {
    pub fn of<'a>(folders: impl Iterator<Item = &'a Folder>) -> Self {
        let mut sizes = Sizes::default();
        let (mut count, mut files) = (0, 0i64);
        for f in folders {
            count += 1;
            files += i64::from(f.files);
            for kind in Kind::ALL {
                *sizes.of_mut(kind) += f.sizes.of(kind);
            }
        }
        let total = sizes.all();
        let parts = Kind::ALL
            .into_iter()
            .zip(["Original", "Results", "Model", "Logs", "Other"])
            .enumerate()
            .map(|(i, (kind, label))| {
                let value = sizes.of(kind);
                StoragePart {
                    label: label.into(),
                    size: words::size(value),
                    fraction: if total > 0. { value / total } else { 0. },
                    hue: i as u8,
                }
            })
            .collect();
        Self {
            about: format!("{} · {}", words::plural(count, "job folder"), words::plural(files, "file")),
            total: words::size(total),
            parts,
        }
    }
}
