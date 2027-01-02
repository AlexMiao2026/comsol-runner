//! Reuse verified originals within one queue registration. No persistent copies
//! or links to a previous job survive cleanup on the helper.
use super::{CHUNK, Entry, Manifest, Stage};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const BUDGET: usize = 128 * 1024 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct Store {
    epoch: u64,
    bytes: usize,
    entries: VecDeque<(String, Arc<Vec<u8>>)>,
}

#[derive(Clone, Default)]
pub(super) struct InputCache(Arc<Mutex<Store>>);

impl InputCache {
    pub fn clear(&self) {
        let mut store = self.0.lock().unwrap();
        *store = Store { epoch: store.epoch.wrapping_add(1), ..Store::default() };
    }

    pub fn prefill(&self, stage: &mut Stage, files: &mut Manifest) -> Result<Vec<usize>, String> {
        let mut indices = vec![];
        let mut copies = vec![];
        let epoch = {
            let store = self.0.lock().unwrap();
            for (i, file) in files.iter().enumerate().filter(|(_, f)| eligible(f)) {
                if let Some((_, bytes)) =
                    store.entries.iter().find(|(sha, bytes)| *sha == file.sha256 && bytes.len() as u64 == file.bytes)
                {
                    indices.push(i);
                    copies.push(bytes.clone());
                }
            }
            store.epoch
        };
        // Never hold the cache lock across disk I/O. Stage verifies the private
        // copy exactly as it verifies a newly uploaded file.
        if !indices.is_empty() {
            *files = order(files, &indices)?;
            for data in copies {
                for part in data.chunks(CHUNK as usize) {
                    stage.write(files, stage.cursor, part).map_err(|e| e.to_string())?;
                }
            }
        }
        stage.cache = Some((self.clone(), epoch));
        Ok(indices)
    }

    pub fn remember(&self, epoch: u64, hash: &str, bytes: Vec<u8>) {
        let mut store = self.0.lock().unwrap();
        if epoch != store.epoch || store.entries.iter().any(|(id, _)| id == hash) {
            return;
        }
        while store.bytes + bytes.len() > BUDGET {
            let Some((_, old)) = store.entries.pop_front() else { return };
            store.bytes -= old.len();
        }
        store.bytes += bytes.len();
        store.entries.push_back((hash.into(), Arc::new(bytes)));
    }
}

pub(super) fn eligible(file: &Entry) -> bool {
    file.path.starts_with("original/") && (256 * 1024..=MAX_FILE).contains(&file.bytes)
}

// Both sides keep the original manifest digest. Only the cursor order changes.
pub(super) fn order(files: &Manifest, indices: &[usize]) -> Result<Manifest, String> {
    if indices.len() > files.len()
        || !indices.windows(2).all(|w| w[0] < w[1])
        || !indices.iter().all(|&i| files.get(i).is_some_and(eligible))
    {
        return Err("Invalid cached input list.".into());
    }
    let mut ordered: Manifest = indices.iter().map(|&i| files[i].clone()).collect();
    ordered.extend(
        files.iter().enumerate().filter(|(i, _)| indices.binary_search(i).is_err()).map(|(_, file)| file.clone()),
    );
    Ok(ordered)
}
