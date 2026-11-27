use crate::{Comparison, Dataset, EvalError, Experiment, check_id};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Record<T> {
    format_version: u32,
    data: T,
}

/// Host-owned JSON archive. Scoped IDs are encoded as individual path components.
/// Writers publish a complete temporary file atomically and cannot replace a prior record.
/// Repeating the same write succeeds, including races between identical writers.
pub struct Archive(PathBuf);
impl Archive {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn save_dataset(&self, dataset: &Dataset) -> Result<(), EvalError> {
        dataset.validate()?;
        let path = self.dataset_path(dataset.tenant(), dataset.name(), dataset.revision())?;
        insert(&path, dataset)
    }

    pub fn dataset(&self, tenant: &str, name: &str, revision: u64) -> Result<Dataset, EvalError> {
        let dataset: Dataset = read(&self.dataset_path(tenant, name, revision)?)?;
        dataset.validate()?;
        if (dataset.tenant(), dataset.name(), dataset.revision()) != (tenant, name, revision) {
            return Err(EvalError::Invalid("dataset identity"));
        }
        Ok(dataset)
    }

    pub fn save(&self, experiment: &Experiment) -> Result<(), EvalError> {
        experiment.validate()?;
        self.save_dataset(&experiment.dataset)?;
        insert(
            &self.experiment_path(experiment.dataset.tenant(), &experiment.id)?,
            experiment,
        )
    }

    pub fn experiment(&self, tenant: &str, id: &str) -> Result<Experiment, EvalError> {
        let experiment: Experiment = read(&self.experiment_path(tenant, id)?)?;
        experiment.validate()?;
        if (experiment.dataset.tenant(), experiment.id.as_str()) != (tenant, id) {
            return Err(EvalError::Invalid("experiment identity"));
        }
        Ok(experiment)
    }

    pub fn compare(
        &self,
        tenant: &str,
        baseline: &str,
        candidate: &str,
    ) -> Result<Vec<Comparison>, EvalError> {
        self.experiment(tenant, baseline)?
            .compare(&self.experiment(tenant, candidate)?)
    }

    fn experiment_path(&self, tenant: &str, id: &str) -> Result<PathBuf, EvalError> {
        Ok(self
            .0
            .join(component(tenant)?)
            .join("experiments")
            .join(component(id)?)
            .with_extension("json"))
    }

    fn dataset_path(&self, tenant: &str, name: &str, revision: u64) -> Result<PathBuf, EvalError> {
        Ok(self
            .0
            .join(component(tenant)?)
            .join("datasets")
            .join(component(name)?)
            .join(format!("{revision}.json")))
    }
}

fn component(id: &str) -> Result<String, EvalError> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    check_id(id)?;
    let mut path = String::with_capacity(id.len() * 2);
    for byte in id.bytes() {
        path.push(char::from(HEX[usize::from(byte >> 4)]));
        path.push(char::from(HEX[usize::from(byte & 15)]));
    }
    Ok(path)
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, EvalError> {
    let file = fs::File::open(path)?;
    let record: Record<T> = serde_json::from_reader(std::io::BufReader::new(file))?;
    if record.format_version != 1 {
        return Err(EvalError::Format);
    }
    Ok(record.data)
}

fn insert<T: Serialize + DeserializeOwned + PartialEq>(
    path: &Path,
    value: &T,
) -> Result<(), EvalError> {
    let parent = path.parent().ok_or(EvalError::Invalid("archive path"))?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer(
        &mut file,
        &Record {
            format_version: 1,
            data: value,
        },
    )?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
            if read::<T>(path)? == *value {
                Ok(())
            } else {
                Err(EvalError::Conflict)
            }
        }
        Err(error) => Err(error.error.into()),
    }
}
