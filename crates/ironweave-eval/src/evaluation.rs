use crate::{Dataset, EvalError, Example, check_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, future::Future};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub name: String,
    pub version: String,
}
impl Version {
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
        }
    }
    fn validate(&self) -> Result<(), EvalError> {
        check_id(&self.name)?;
        check_id(&self.version)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetConfig {
    pub target: Version,
    pub settings: Value,
}
impl TargetConfig {
    pub fn new(name: &str, version: &str, settings: Value) -> Self {
        Self {
            target: Version::new(name, version),
            settings,
        }
    }
}

#[derive(Debug, Copy, Clone, Ord, PartialOrd, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Score(u8);
impl TryFrom<u8> for Score {
    type Error = EvalError;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value <= 100 {
            Ok(Self(value))
        } else {
            Err(EvalError::Invalid("score outside 0..=100"))
        }
    }
}
impl From<Score> for u8 {
    fn from(score: Score) -> Self {
        score.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Assessment {
    Scored { score: Score },
    Incomplete { reason: String },
    EvaluatorError { reason: String },
    TargetError { reason: String },
}
impl Assessment {
    pub fn scored(score: u8) -> Result<Self, EvalError> {
        Ok(Self::Scored {
            score: Score::try_from(score)?,
        })
    }
}

/// A local program or an asynchronous judge. Reference-free judges may score an
/// example with no reference. Return an explicit error for an unavailable judge.
///
/// ```
/// use ironweave_eval::{Assessment, Evaluator, Example, Version};
/// use serde_json::Value;
/// struct Nonempty;
/// impl Evaluator for Nonempty {
///     fn version(&self) -> Version { Version::new("nonempty", "1") }
///     async fn evaluate(&self, _: &Example, output: &Value) -> Assessment {
///         Assessment::scored(if output.is_null() {0} else {100}).unwrap()
///     }
/// }
/// ```
pub trait Evaluator: Sync {
    fn version(&self) -> Version;
    fn evaluate(
        &self,
        example: &Example,
        output: &Value,
    ) -> impl Future<Output = Assessment> + Send;
}

pub struct ExactMatch;
impl Evaluator for ExactMatch {
    fn version(&self) -> Version {
        Version::new("exact-match", "1")
    }
    async fn evaluate(&self, example: &Example, output: &Value) -> Assessment {
        match &example.reference {
            None | Some(Value::Null) => Assessment::Incomplete {
                reason: "missing reference".into(),
            },
            Some(reference) => Assessment::Scored {
                score: Score(if output == reference { 100 } else { 0 }),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExampleResult {
    pub output: Value,
    pub assessment: Assessment,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Experiment {
    pub id: String,
    pub dataset: Dataset,
    pub target: TargetConfig,
    pub evaluator: Version,
    pub results: BTreeMap<String, ExampleResult>,
}

impl Dataset {
    /// Evaluate in dataset order. The target sees only the input; a failed invocation
    /// is recorded per example and the remaining inputs still run.
    pub async fn run<F, Fut>(
        &self,
        id: &str,
        config: &TargetConfig,
        mut target: F,
        evaluator: &impl Evaluator,
    ) -> Result<Experiment, EvalError>
    where
        F: FnMut(Value) -> Fut,
        Fut: Future<Output = Result<Value, String>>,
    {
        check_id(id)?;
        self.validate()?;
        config.target.validate()?;
        let version = evaluator.version();
        version.validate()?;
        let mut results = BTreeMap::new();
        for example in self.examples() {
            let result = match target(example.input.clone()).await {
                Ok(output) => ExampleResult {
                    assessment: evaluator.evaluate(example, &output).await,
                    output,
                },
                Err(reason) => ExampleResult {
                    assessment: Assessment::TargetError { reason },
                    output: Value::Null,
                },
            };
            results.insert(example.id.clone(), result);
        }
        Ok(Experiment {
            id: id.into(),
            dataset: self.clone(),
            target: config.clone(),
            evaluator: version,
            results,
        })
    }
}
impl Experiment {
    pub(crate) fn validate(&self) -> Result<(), EvalError> {
        self.dataset.validate()?;
        check_id(&self.id)?;
        self.target.target.validate()?;
        self.evaluator.validate()?;
        if self.results.len() != self.dataset.examples().len()
            || self
                .dataset
                .examples()
                .iter()
                .any(|e| !self.results.contains_key(&e.id))
        {
            return Err(EvalError::Invalid("experiment result IDs"));
        }
        Ok(())
    }
    pub fn compare(&self, candidate: &Self) -> Result<Vec<Comparison>, EvalError> {
        self.validate()?;
        candidate.validate()?;
        if self.dataset != candidate.dataset || self.evaluator != candidate.evaluator {
            return Err(EvalError::Incompatible);
        }
        Ok(self
            .dataset
            .examples()
            .iter()
            .map(|example| {
                let baseline = &self.results[&example.id].assessment;
                let candidate = &candidate.results[&example.id].assessment;
                let change = match (baseline, candidate) {
                    (Assessment::Scored { score: a }, Assessment::Scored { score: b }) => {
                        match b.cmp(a) {
                            std::cmp::Ordering::Less => Change::Regressed,
                            std::cmp::Ordering::Equal => Change::Unchanged,
                            std::cmp::Ordering::Greater => Change::Improved,
                        }
                    }
                    _ => Change::Unscored,
                };
                Comparison {
                    example_id: example.id.clone(),
                    baseline: baseline.clone(),
                    candidate: candidate.clone(),
                    change,
                }
            })
            .collect())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Regressed,
    Improved,
    Unchanged,
    Unscored,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Comparison {
    pub example_id: String,
    pub baseline: Assessment,
    pub candidate: Assessment,
    pub change: Change,
}
