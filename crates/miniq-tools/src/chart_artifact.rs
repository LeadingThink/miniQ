use async_trait::async_trait;
use miniq_protocol::RiskLevel;
use miniq_sandbox::Risk;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::router::{parse_input, Tool, ToolContext, ToolError};

const MAX_SOURCE_BYTES: usize = 512 * 1024;
const MAX_TITLE_CHARS: usize = 160;

pub struct CreateChartArtifactTool;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Input {
    #[schemars(length(min = 1, max = 160))]
    title: String,
    /// Parameter-driven numeric line and point data. Each frame and readout
    /// corresponds to one ascending slider value.
    spec: Chart,
}

type Point = [f64; 2];

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Readout {
    #[schemars(length(min = 1, max = 120))]
    label: String,
    #[schemars(length(min = 2, max = 241))]
    values: Vec<f64>,
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Series {
    #[schemars(length(min = 1, max = 120))]
    label: String,
    /// Fixed series points. Supply either points or frames.
    #[schemars(length(min = 1, max = 384))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    points: Option<Vec<Point>>,
    /// One array of 1–384 points per slider value.
    #[schemars(length(min = 2, max = 241))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frames: Option<Vec<Vec<Point>>>,
    #[serde(default)]
    dashed: bool,
    #[serde(default)]
    markers: bool,
}

#[derive(Deserialize, serde::Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Chart {
    parameter: Readout,
    /// Increasing horizontal axis bounds [min, max].
    x: Point,
    /// Increasing vertical axis bounds [min, max].
    y: Point,
    #[schemars(length(min = 1, max = 6))]
    series: Vec<Series>,
    #[schemars(length(max = 6))]
    #[serde(default)]
    readouts: Vec<Readout>,
}

fn valid_number(value: f64) -> bool {
    value.is_finite() && value.abs() <= 1e12
}

fn valid_label(value: &str) -> bool {
    !value.trim().is_empty() && value.encode_utf16().count() <= 120
}

fn valid_points(points: &[Point]) -> bool {
    (1..=384).contains(&points.len()) && points.iter().flatten().copied().all(valid_number)
}

impl Chart {
    fn validate(&self) -> Result<(), ToolError> {
        let values = &self.parameter.values;
        let size = values.len();
        let range = |[min, max]: Point| {
            valid_number(min)
                && valid_number(max)
                && max - min >= 1e-12_f64.max(min.abs().max(max.abs()) * 1e-12)
        };
        if !(2..=241).contains(&size)
            || !valid_label(&self.parameter.label)
            || !values.iter().copied().all(valid_number)
            || values.windows(2).any(|p| p[0] >= p[1])
            || !range(self.x)
            || !range(self.y)
        {
            return Err(ToolError::InvalidInput(
                "use ascending parameter values and increasing x and y ranges".into(),
            ));
        }
        if !(1..=6).contains(&self.series.len())
            || self.series.iter().any(|series| {
                !valid_label(&series.label)
                    || !match (&series.points, &series.frames) {
                        (Some(points), None) => valid_points(points),
                        (None, Some(frames)) => {
                            frames.len() == size && frames.iter().all(|points| valid_points(points))
                        }
                        _ => false,
                    }
            })
        {
            return Err(ToolError::InvalidInput(
                "each series needs points or one frame per parameter value".into(),
            ));
        }
        if self.readouts.len() > 6
            || self.readouts.iter().any(|readout| {
                !valid_label(&readout.label)
                    || readout.values.len() != size
                    || !readout.values.iter().copied().all(valid_number)
            })
        {
            return Err(ToolError::InvalidInput(
                "each readout needs one number per parameter value".into(),
            ));
        }
        Ok(())
    }
}

#[async_trait]
impl Tool for CreateChartArtifactTool {
    fn name(&self) -> &str {
        "create_chart_artifact"
    }

    fn description(&self) -> &str {
        "Create a parameter-driven line or point chart in this conversation. Cite the returned artifactId alone in a closed miniq-chart code fence. Provide numeric data only."
    }

    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(Input)).expect("chart artifact schema")
    }

    fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
        Risk {
            level: RiskLevel::Medium,
            reason: "stores chart data in the current conversation".into(),
        }
    }

    async fn execute(&self, ctx: &ToolContext, input: Value) -> Result<Value, ToolError> {
        let input: Input = parse_input(input)?;
        let title = input.title.trim();
        if title.is_empty() || input.title.chars().count() > MAX_TITLE_CHARS {
            return Err(ToolError::InvalidInput(format!(
                "title must contain 1–{MAX_TITLE_CHARS} characters"
            )));
        }
        input.spec.validate()?;
        let content = serde_json::to_string(&input.spec)
            .map_err(|error| ToolError::InvalidInput(error.to_string()))?;
        if content.len() > MAX_SOURCE_BYTES {
            return Err(ToolError::InvalidInput(
                "chart data must be at most 512 KiB".into(),
            ));
        }
        let (Some(store), Some(session_id)) = (&ctx.memory, &ctx.memory_session) else {
            return Err(ToolError::ExecutionFailed(
                "chart artifacts require an active session".into(),
            ));
        };
        let artifact = store
            .create_chart_artifact(session_id, title, &content)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        Ok(json!({"artifactId": artifact.id, "artifact": artifact}))
    }
}
