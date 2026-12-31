use std::{collections::BTreeMap, path::Path};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Task {
    FoundationFormwork,
    WallFormwork,
    ColumnFormwork,
    BeamFormwork,
    SlabFormwork,
    StairFormwork,
    Reinforcement,
    Concrete,
    Steelwork,
    Brickwork,
    Blockwork,
    Partition,
    Plaster,
    Paint,
    DoorFrame,
    Door,
    Ceiling,
    Tiling,
    WoodFlooring,
}

impl Task {
    pub fn unit(self) -> &'static str {
        match self {
            Task::Concrete | Task::Brickwork | Task::Blockwork => "m3",
            Task::Reinforcement | Task::Steelwork => "kg",
            Task::DoorFrame => "each",
            _ => "m2",
        }
    }
}

#[derive(Clone, Serialize)]
pub struct Figure {
    pub worker_days: f64,
    pub source: String,
}

/// Worker-days per unit of work, read from the labour file.
#[derive(Default)]
pub struct Labour {
    pub figures: BTreeMap<Task, Figure>,
    /// Changes whenever the file does.
    pub version: String,
}

#[derive(Deserialize)]
struct Row {
    task: Task,
    unit: String,
    worker_days: Option<f64>,
    source: String,
}

impl Labour {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|_| {
            let example = "Copy labour.example.csv to it and fill in the figures.";
            format!("There is no labour file at {}. {example}", path.display())
        })?;
        Self::parse(&text)
    }

    /// A row without a figure is allowed, and its work is reported as having no time.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut figures = BTreeMap::new();
        for row in csv::Reader::from_reader(text.as_bytes()).deserialize() {
            let row: Row =
                row.map_err(|error| format!("The labour file has a bad row: {error}"))?;
            let task = row.task;
            if row.unit != task.unit() {
                return Err(format!(
                    "{task:?} must be per {}, not {}.",
                    task.unit(),
                    row.unit
                ));
            }
            let Some(worker_days) = row.worker_days else {
                continue;
            };
            if !(worker_days > 0.0 && worker_days.is_finite()) || row.source.trim().is_empty() {
                return Err(format!("{task:?} needs a figure above zero and a source."));
            }
            let source = row.source;
            let figure = Figure {
                worker_days,
                source,
            };
            if figures.insert(task, figure).is_some() {
                return Err(format!("{task:?} is listed twice in the labour file."));
            }
        }
        // FNV-1a, because the standard hasher may change between Rust versions.
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
        });
        Ok(Self {
            figures,
            version: format!("{hash:016x}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(row: &str) -> String {
        let text = format!("task,unit,worker_days,source\n{row}\n");
        Labour::parse(&text).err().unwrap()
    }

    #[test]
    fn reads_figures_and_skips_blank_ones() {
        let labour = Labour::parse(
            "task,unit,worker_days,source,note\nconcrete,m3,2,Ours,\nplaster,m2,,,to do\n",
        )
        .unwrap();
        assert_eq!(labour.figures.len(), 1);
        assert_eq!(labour.figures[&Task::Concrete].worker_days, 2.0);
    }

    #[test]
    fn the_example_file_is_valid_and_empty() {
        let labour = Labour::parse(include_str!("../labour.example.csv")).unwrap();
        assert!(labour.figures.is_empty());
    }

    #[test]
    fn explains_bad_rows() {
        assert!(error("concrete,m2,2,Ours").contains("per m3"));
        assert!(error("concrete,m3,2,").contains("source"));
        assert!(error("concrete,m3,-1,Ours").contains("above zero"));
        assert!(error("magic,m3,2,Ours").contains("bad row"));
        assert!(error("concrete,m3,2,Ours\nconcrete,m3,3,Ours").contains("twice"));
    }
}
