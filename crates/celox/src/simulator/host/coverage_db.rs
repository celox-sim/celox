//! Host-side execution of IEEE 1800-2023 19.9 coverage database tasks
//! (`$set_coverage_db_name`, `$load_coverage_db`) and Rust API helpers.

use std::path::{Path, PathBuf};

use celox_design::{HostRequestSite, Severity};
use celox_heap::coverage::{CoverageDatabase, CoverageDbError};
use celox_runtime::{Halt, SimulatorErrorCode};
use num_traits::Zero;

use crate::backend::SimBackend;
use crate::ir::SignalSlot;
use crate::simulator::Simulator;

use serde::{Deserialize, Serialize};

/// Per-simulator state for `$set_coverage_db_name` auto-saving.
#[derive(Clone, Debug, Default)]
pub(crate) struct CoverageDbControl {
    /// Target path set by `$set_coverage_db_name` or [`Simulator::set_coverage_db_name`].
    pub(crate) path: Option<PathBuf>,
    /// Whether the database has already been flushed at simulation finish.
    pub(crate) saved: bool,
    /// Suppress auto-saving on finish (used for differential shadow copies).
    pub(crate) suppress_save: bool,
}

/// Source-driven coverage database output configuration, separate from core
/// execution state. Hosts can serialize this alongside a core checkpoint and
/// restore it before resuming execution.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageDbState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    #[serde(default)]
    saved: bool,
}

impl CoverageDbState {
    /// Configured automatic coverage database output path, if any.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Whether the configured automatic coverage database has already been flushed.
    pub fn is_saved(&self) -> bool {
        self.saved
    }
}

impl<B: SimBackend> Simulator<B> {
    /// Export covergroup coverage (live instances merged with any loaded
    /// databases) as a portable, mergeable [`CoverageDatabase`].
    pub fn coverage_database(&self) -> CoverageDatabase {
        self.backend.heap().coverage_database()
    }

    /// Save the current coverage database to `path` as pretty-printed JSON.
    pub fn save_coverage_db(&self, path: impl AsRef<Path>) -> Result<(), CoverageDbError> {
        self.coverage_database().write_file(path)
    }

    /// Load a [`CoverageDatabase`] from `path` and merge its type-level
    /// coverage into this simulator (IEEE 1800-2023 19.9).
    ///
    /// Live covergroup instances' own coverage (`get_inst_coverage`) is not
    /// modified.
    pub fn load_coverage_db(&mut self, path: impl AsRef<Path>) -> Result<(), CoverageDbError> {
        let db = CoverageDatabase::read_file(path)?;
        self.load_coverage_database(db);
        Ok(())
    }

    /// Merge an in-memory [`CoverageDatabase`] into this simulator's
    /// type-level coverage (IEEE 1800-2023 19.9).
    pub fn load_coverage_database(&mut self, db: CoverageDatabase) {
        self.backend.heap_mut().load_coverage_database(db);
    }

    /// Configure the coverage database output path, as `$set_coverage_db_name`
    /// does (IEEE 1800-2023 19.9). The database is written automatically when
    /// the simulation finishes (`$finish`, `Simulation::finish`, or
    /// `Simulation::finish_outputs`).
    pub fn set_coverage_db_name(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        if path.as_os_str().is_empty() {
            self.coverage_db.path = None;
            self.coverage_db.saved = false;
        } else {
            self.coverage_db.path = Some(path);
            self.coverage_db.saved = false;
        }
    }

    /// The coverage database path currently configured by
    /// `$set_coverage_db_name` or [`Self::set_coverage_db_name`].
    pub fn coverage_db_name(&self) -> Option<&Path> {
        self.coverage_db.path.as_deref()
    }

    /// Capture source-driven coverage database output configuration for
    /// system-checkpoint persistence.
    pub fn coverage_db_state(&self) -> CoverageDbState {
        CoverageDbState {
            path: self.coverage_db.path.clone(),
            saved: self.coverage_db.saved,
        }
    }

    /// Restore source-driven coverage database output configuration captured
    /// by [`Self::coverage_db_state`].
    pub fn restore_coverage_db_state(&mut self, state: CoverageDbState) {
        self.coverage_db.path = state.path;
        self.coverage_db.saved = state.saved;
    }

    /// Save the coverage database through the simulation's file I/O backend if
    /// a path was configured and has not yet been written.
    pub(crate) fn flush_coverage_db(&mut self) -> Result<(), CoverageDbError> {
        if self.coverage_db.suppress_save || self.coverage_db.saved {
            return Ok(());
        }
        let Some(path) = self.coverage_db.path.clone() else {
            return Ok(());
        };
        let mut json = self.coverage_database().to_json_pretty()?;
        json.push('\n');
        self.files_mut().write_bytes(&path, json.as_bytes())?;
        self.coverage_db.saved = true;
        Ok(())
    }

    pub(crate) fn run_coverage_db_request(
        &mut self,
        site: &HostRequestSite<SignalSlot>,
    ) -> Result<(), Halt> {
        let Some(arg) = site.args.first() else {
            return Err(Halt::Error(SimulatorErrorCode::InternalError));
        };
        let (value, mask) = self.backend.get_four_state(arg.id);
        if !mask.is_zero() {
            let task = if site.operation == 0 {
                "$set_coverage_db_name"
            } else {
                "$load_coverage_db"
            };
            return Err(Halt::Error(SimulatorErrorCode::Runtime {
                message: format!("{task} filename contains x or z"),
                signals: Vec::new(),
            }));
        }
        let path = self.request_filename(arg, &value).map_err(|message| {
            Halt::Error(SimulatorErrorCode::Runtime {
                message,
                signals: Vec::new(),
            })
        })?;
        match site.operation {
            0 => {
                // `$set_coverage_db_name(filename)`
                if path.is_empty() {
                    self.report_file_message(
                        Severity::Warning,
                        "$set_coverage_db_name: empty filename",
                        None,
                        None,
                    );
                    self.coverage_db.path = None;
                    self.coverage_db.saved = false;
                } else {
                    self.coverage_db.path = Some(PathBuf::from(path));
                    self.coverage_db.saved = false;
                }
                Ok(())
            }
            1 => {
                // `$load_coverage_db(filename)`
                if path.is_empty() {
                    self.report_file_message(
                        Severity::Warning,
                        "$load_coverage_db: empty filename",
                        None,
                        None,
                    );
                    return Ok(());
                }
                let loaded = self
                    .files_mut()
                    .read_to_string(&path)
                    .map_err(CoverageDbError::from)
                    .and_then(|text| CoverageDatabase::from_json(&text));
                match loaded {
                    Ok(db) => {
                        self.backend.heap_mut().load_coverage_database(db);
                    }
                    Err(CoverageDbError::Io(err)) if err.kind() == std::io::ErrorKind::NotFound => {
                        self.report_file_message(
                            Severity::Warning,
                            &format!("$load_coverage_db: cannot open `{path}`: {err}"),
                            None,
                            None,
                        );
                    }
                    Err(err) => {
                        self.report_file_message(
                            Severity::Error,
                            &format!("$load_coverage_db: failed to load `{path}`: {err}"),
                            None,
                            None,
                        );
                    }
                }
                Ok(())
            }
            _ => Err(Halt::Error(SimulatorErrorCode::InternalError)),
        }
    }
}
