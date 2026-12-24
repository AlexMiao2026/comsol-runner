//! Keep exact MB values and the pause owner through checks, edits and undo.

use super::probe::Description;
use crate::shared::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Record {
    pub id: String,
    pub name: String,
    pub address: Option<String>,
    pub info: Description,
    pub core_limit: u32,
    pub memory_limit_mb: u32,
    pub gpu_allowed: bool,
    pub disk_keep_mb: u32,
    pub paused_by: Option<String>,
    pub seen_at: Option<i64>,
    pub removed_at: Option<i64>,
}

impl Record {
    pub fn get(db: &Connection, id: &str) -> Result<Option<Self>> {
        Ok(db.query_row("SELECT * FROM machine WHERE id=?", [id], Self::read).optional()?)
    }

    pub fn read(row: &Row) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            address: row.get("address")?,
            info: Description {
                system: row.get("system")?,
                chip: row.get("chip")?,
                cores: row.get("cores")?,
                memory_mb: row.get("memory_mb")?,
                gpu: row.get::<_, Option<String>>("gpu_name")?.zip(row.get("gpu_memory_mb")?),
                comsol: row.get("comsol_path")?,
                version: row.get::<_, Option<String>>("comsol_version")?.unwrap_or_default(),
                folder: row.get("job_folder")?,
            },
            core_limit: row.get("core_limit")?,
            memory_limit_mb: row.get("memory_limit_mb")?,
            gpu_allowed: row.get("gpu_allowed")?,
            disk_keep_mb: row.get("disk_keep_mb")?,
            paused_by: row.get("paused_by")?,
            seen_at: row.get("seen_at")?,
            removed_at: row.get("removed_at")?,
        })
    }

    pub fn new(id: String, name: String, address: Option<String>, info: Description) -> Self {
        // Start with four fifths of RAM, rounded down to whole GB.
        let gb = (u64::from(info.memory_mb) * 4 / 5 / 1024).max(1);
        Self {
            id,
            name,
            address,
            core_limit: info.cores,
            memory_limit_mb: (gb * 1024).min(u64::from(info.memory_mb)) as u32,
            gpu_allowed: true,
            disk_keep_mb: 10 * 1024,
            paused_by: None,
            seen_at: Some(super::now()),
            removed_at: None,
            info,
        }
    }

    pub fn refresh(&mut self, mut info: Description, keep_paths: bool) {
        if keep_paths {
            info.folder.clone_from(&self.info.folder);
            // The remote helper only discovers the default installation. Custom remote paths
            // have no verified version until the helper identifies the same folder.
            if !self.info.comsol.is_empty()
                && self.info.comsol != info.comsol
                && (self.address.is_none() || self.info.version.is_empty())
            {
                info.comsol.clone_from(&self.info.comsol);
                info.version.clone_from(&self.info.version);
            }
        }
        self.core_limit = self.core_limit.min(info.cores);
        self.memory_limit_mb = self.memory_limit_mb.min(info.memory_mb);
        self.info = info;
        self.seen_at = Some(super::now());
    }

    pub fn save(&self, db: &Connection) -> Result<()> {
        let info = &self.info;
        let (gpu, gpu_mb) = info.gpu.as_ref().map(|(name, mb)| (name, mb)).unzip();
        db.execute(
            "INSERT INTO machine (id,name,address,comsol_path,job_folder,system,chip,cores,memory_mb,
                 gpu_name,gpu_memory_mb,core_limit,memory_limit_mb,gpu_allowed,disk_keep_mb,paused_by,
                 comsol_version,seen_at,removed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)
             ON CONFLICT(id) DO UPDATE SET
                 name=?2,address=?3,comsol_path=?4,job_folder=?5,system=?6,chip=?7,cores=?8,memory_mb=?9,
                 gpu_name=?10,gpu_memory_mb=?11,core_limit=?12,memory_limit_mb=?13,gpu_allowed=?14,
                 disk_keep_mb=?15,paused_by=?16,comsol_version=?17,seen_at=?18,removed_at=?19",
            params![
                self.id,
                self.name,
                self.address,
                info.comsol,
                info.folder,
                info.system,
                info.chip,
                info.cores,
                info.memory_mb,
                gpu,
                gpu_mb,
                self.core_limit,
                self.memory_limit_mb,
                self.gpu_allowed,
                self.disk_keep_mb,
                self.paused_by,
                (!info.version.is_empty()).then_some(&info.version),
                self.seen_at,
                self.removed_at,
            ],
        )?;
        Ok(())
    }
}
