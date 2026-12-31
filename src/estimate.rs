use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    labour::{Figure, Labour, Task},
    schedule::{self, Job},
    sequence::{self, Element, Kind, Step},
};

const MOST_WORKERS: u32 = 200;
const STEEL_KG_PER_M3: f64 = 7850.0;
/// A slab has a floor below it when another slab lies at least this far underneath, in metres.
const CLEAR_HEIGHT: f64 = 1.0;
/// Room to work around each element, in metres.
const WORKING_MARGIN: f64 = 1.0;

/// IS 456:2000, clause 13.5.1: at least 7 days of moist curing with ordinary Portland cement.
const CURING: u32 = 7;
/// IS 456:2000, clause 11.3.1: 16 to 24 hours for column, wall and beam sides.
const SIDE_FORMS: u32 = 1;

#[derive(Deserialize)]
pub struct Layer {
    pub material: String,
    /// Metres, or 0 when the model doesn't say.
    pub thickness: f64,
}

/// An element with quantities measured from its shape, in metres.
#[derive(Deserialize)]
pub struct Measured {
    #[serde(flatten)]
    pub element: Element,
    pub volume: f64,
    /// Upright faces.
    pub side: f64,
    /// Upward faces.
    pub top: f64,
    /// Width times height of a door or window.
    pub opening: Option<f64>,
    pub layers: Vec<Layer>,
}

/// Everything here is an assumption, not a published figure.
#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub workers: u32,
    pub days_per_week: u32,
    pub area_per_worker: f64,
    /// Used only when the model has no reinforcement of its own.
    pub steel_kg_per_m3: f64,
    pub days_before_building_on_slab: u32,
    /// Before plastering new masonry, and before painting new plaster.
    pub drying_days: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            workers: 10,
            days_per_week: 6,
            area_per_worker: 8.0,
            steel_kg_per_m3: 100.0,
            days_before_building_on_slab: 3,
            drying_days: 7,
        }
    }
}

impl Settings {
    fn validate(&self) -> Result<(), String> {
        let positive = |value: f64| value > 0.0 && value.is_finite();
        if !(1..=MOST_WORKERS).contains(&self.workers) {
            return Err(format!("Workers must be between 1 and {MOST_WORKERS}."));
        }
        if !(1..=7).contains(&self.days_per_week) {
            return Err("Working days per week must be between 1 and 7.".into());
        }
        if !positive(self.area_per_worker) {
            return Err("Area per worker must be above zero.".into());
        }
        if !(positive(self.steel_kg_per_m3) || self.steel_kg_per_m3 == 0.0) {
            return Err("Steel per cubic metre can't be negative.".into());
        }
        if self.days_before_building_on_slab > 365 || self.drying_days > 365 {
            return Err("Waiting times can't be longer than a year.".into());
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Activity {
    pub step: usize,
    pub task: Task,
    pub quantity: f64,
    pub unit: &'static str,
    pub worker_days: f64,
    pub crew: u32,
    /// Calendar days from the start. `end` is the first day after the work.
    pub start: u32,
    pub end: u32,
    /// Days before anything can be built on this, and before finishes below or beside it.
    pub wait: u32,
    pub finish_wait: u32,
    pub short_of_workers: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NoMaterial,
    NotRecognised,
    NoFigure,
}

/// Work left out of the time, grouped so that a person can deal with each once.
#[derive(Serialize)]
pub struct Untimed {
    pub reason: Reason,
    pub class: String,
    pub material: Option<String>,
    pub ids: Vec<u32>,
}

#[derive(Serialize)]
pub struct Estimate {
    /// Days to finish with 1, 2, 3... workers.
    pub days: Vec<u32>,
    pub steps: Vec<Step>,
    pub activities: Vec<Activity>,
    pub untimed: Vec<Untimed>,
    /// Elements with time for at least part of their work.
    pub timed: usize,
    pub elements: usize,
    pub settings: Settings,
    pub figures: BTreeMap<Task, Figure>,
    pub labour_version: String,
    pub rules_version: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Material {
    Concrete,
    Brick,
    Block,
    Board,
    Stud,
    Steel,
    Tile,
    WoodFloor,
    /// Steel sheet that stays in place as the form for a slab.
    Deck,
    /// Known, but no labour figure covers it.
    Other,
    /// Gaps and films that take no time of their own.
    Nothing,
    Unknown,
}

fn material(name: &str) -> Material {
    let name = name.to_lowercase();
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).collect();
    let has = |any: &[&str]| words.iter().any(|word| any.contains(word));
    if has(&["precast", "insulation"]) {
        Material::Other
    } else if has(&["decking", "deck"]) {
        Material::Deck
    } else if has(&["air", "grout"]) {
        Material::Nothing
    } else if has(&["block", "blocks", "aerated", "aac", "cmu"]) || name.contains("masonry unit") {
        Material::Block
    } else if has(&["brick", "bricks"]) {
        Material::Brick
    } else if has(&["concrete"]) {
        Material::Concrete
    } else if has(&["stud", "studs"]) {
        Material::Stud
    } else if has(&["plasterboard", "gypsum", "drywall"]) {
        Material::Board
    } else if has(&["steel"]) {
        Material::Steel
    } else if has(&["tile", "tiles"]) {
        Material::Tile
    } else if has(&["wood", "timber", "oak"]) && has(&["flooring", "floor"]) {
        Material::WoodFloor
    } else if has(&[
        "wood",
        "timber",
        "lumber",
        "plywood",
        "glass",
        "aluminum",
        "aluminium",
        "membrane",
        "roofing",
        "asphalt",
        "grass",
        "carpet",
    ]) {
        Material::Other
    } else {
        Material::Unknown
    }
}

#[derive(Default)]
struct Takeoff {
    tasks: Vec<(Task, f64)>,
    untimed: Vec<(Reason, Option<String>)>,
}

struct Context<'a> {
    settings: &'a Settings,
    modelled_steel: bool,
    on_ground: BTreeSet<u32>,
}

fn is(part: &Measured, class: &str) -> bool {
    part.element.class.starts_with(class)
}

fn take_off(part: &Measured, context: &Context) -> Takeoff {
    let mut result = Takeoff::default();
    let kind = sequence::kind(&part.element);
    match kind {
        Kind::Reinforcement => {
            let weight = part.volume * STEEL_KG_PER_M3;
            result.tasks.push((Task::Reinforcement, weight));
            return result;
        }
        Kind::Openings if is(part, "IfcDoor") => {
            let [width, height, depth] = size(&part.element);
            let area = part.opening.unwrap_or(width.hypot(depth) * height);
            result
                .tasks
                .extend([(Task::DoorFrame, 1.0), (Task::Door, area)]);
            return result;
        }
        Kind::Openings | Kind::Fitout => {
            result.untimed.push((Reason::NoFigure, None));
            return result;
        }
        _ if is(part, "IfcRailing") || is(part, "IfcPile") => {
            result.untimed.push((Reason::NoFigure, None));
            return result;
        }
        _ => {}
    }

    let known: Vec<(&Layer, Material)> = (part.layers.iter())
        .map(|layer| (layer, material(&layer.material)))
        .filter(|&(_, material)| material != Material::Nothing)
        .collect();
    if known.is_empty() {
        result.untimed.push((Reason::NoMaterial, None));
        return result;
    }
    let thickness: f64 = part.layers.iter().map(|layer| layer.thickness).sum();
    if thickness == 0.0 && known.len() > 1 {
        // Several materials and no thicknesses, so the volume can't be shared out.
        let names: Vec<&str> = known
            .iter()
            .map(|(layer, _)| layer.material.as_str())
            .collect();
        (result.untimed).push((Reason::NotRecognised, Some(names.join(" + "))));
        return result;
    }
    let upright = is(part, "IfcWall");
    let area = match (thickness > 0.0, upright) {
        (true, _) => part.volume / thickness,
        (false, true) => part.side / 2.0,
        (false, false) => part.top,
    };

    let mut concrete = 0.0;
    let mut masonry = false;
    let mut boards = 0.0;
    let mut studs = false;
    let mut ceiling = false;
    for &(layer, material) in &known {
        let volume = match thickness > 0.0 {
            true => part.volume * layer.thickness / thickness,
            false => part.volume,
        };
        let name = || Some(layer.material.clone());
        let covering = is(part, "IfcCovering");
        match material {
            Material::Concrete => concrete += volume,
            Material::Brick | Material::Block if upright => {
                let brick = material == Material::Brick;
                let task = if brick {
                    Task::Brickwork
                } else {
                    Task::Blockwork
                };
                result.tasks.push((task, volume));
                masonry = true;
            }
            Material::Board | Material::Stud if covering => ceiling = true,
            Material::Board => boards += 1.0,
            Material::Stud => studs = true,
            Material::Steel if kind <= Kind::Slabs && !upright => {
                let weight = volume * STEEL_KG_PER_M3;
                result.tasks.push((Task::Steelwork, weight));
            }
            Material::Tile if layer.material.to_lowercase().contains("ceiling") => ceiling = true,
            Material::Tile => result.tasks.push((Task::Tiling, area)),
            Material::WoodFloor if kind == Kind::Finishes => {
                result.tasks.push((Task::WoodFlooring, area));
            }
            Material::Unknown => result.untimed.push((Reason::NotRecognised, name())),
            _ => result.untimed.push((Reason::NoFigure, name())),
        }
    }
    if is(part, "IfcCovering") {
        if ceiling {
            result.tasks.push((Task::Ceiling, part.top.max(area)));
        }
        return result;
    }
    if upright && (studs || boards > 0.0) {
        // The figure is for a wall boarded on both sides, so a lining counts as half.
        let share = if boards > 0.0 { boards / 2.0 } else { 1.0 };
        result.tasks.push((Task::Partition, area * share));
    }
    if upright && masonry && known.len() == 1 {
        // Bare masonry. Where the model has layers, only those are counted.
        let faces = area * 2.0;
        result
            .tasks
            .extend([(Task::Plaster, faces), (Task::Paint, faces)]);
    }
    if concrete > 0.0 {
        let id = part.element.id;
        let decked = known
            .iter()
            .any(|&(_, material)| material == Material::Deck);
        let (form, faces) = match kind {
            Kind::Foundations => (Task::FoundationFormwork, part.side),
            Kind::Slabs if context.on_ground.contains(&id) => (Task::FoundationFormwork, part.side),
            Kind::Slabs if decked => (Task::SlabFormwork, part.side),
            Kind::Slabs => (Task::SlabFormwork, part.top + part.side),
            Kind::Beams if is(part, "IfcStair") || is(part, "IfcRamp") => {
                (Task::StairFormwork, part.top + part.side)
            }
            Kind::Beams => (Task::BeamFormwork, part.top + part.side),
            _ if upright && known.len() > 1 => (Task::WallFormwork, area * 2.0),
            _ if upright => (Task::WallFormwork, part.side),
            _ => (Task::ColumnFormwork, part.side),
        };
        result.tasks.push((form, faces));
        if !context.modelled_steel {
            let steel = concrete * context.settings.steel_kg_per_m3;
            result.tasks.push((Task::Reinforcement, steel));
        }
        result.tasks.push((Task::Concrete, concrete));
    }
    result
}

fn size(element: &Element) -> [f64; 3] {
    [0, 1, 2].map(|axis| element.max[axis] - element.min[axis])
}

/// Slabs with neither a floor nor a beam beneath them, which need edge forms but no props.
/// Floors are matched by their boxes, which can only make a slab look more covered than it is.
fn ground_slabs(parts: &[Measured]) -> BTreeSet<u32> {
    let of = |wanted: Kind| -> Vec<&Measured> {
        (parts.iter())
            .filter(|part| sequence::kind(&part.element) == wanted)
            .collect()
    };
    let (mut slabs, beams) = (of(Kind::Slabs), of(Kind::Beams));
    slabs.sort_by(|a, b| a.element.min[1].total_cmp(&b.element.min[1]));
    let mut raised: Vec<&Measured> = Vec::new();
    let mut ground = BTreeSet::new();
    for &part in &slabs {
        let slab = &part.element;
        let covered: f64 = (slabs.iter().map(|below| &below.element))
            .filter(|below| below.max[1] <= slab.min[1] - CLEAR_HEIGHT)
            .map(|below| {
                let shared = [0, 2].map(|axis| {
                    (slab.max[axis].min(below.max[axis]) - slab.min[axis].max(below.min[axis]))
                        .max(0.0)
                });
                shared[0] * shared[1]
            })
            .sum();
        let held = |below: &&Measured| sequence::rests_on(slab, &below.element);
        if covered > part.top / 2.0 || beams.iter().chain(&raised).any(held) {
            raised.push(part);
        } else {
            ground.insert(slab.id);
        }
    }
    ground
}

/// IS 456:2000, clause 11.3.1: when props may come out from under a span. A slab's span is
/// taken from its whole outline, which can only make the wait longer than needed.
fn props(part: &Measured) -> u32 {
    let [width, _, depth] = size(&part.element);
    if is(part, "IfcBeam") || is(part, "IfcMember") {
        if width.hypot(depth) > 6.0 { 21 } else { 14 }
    } else if width.min(depth) > 4.5 {
        14
    } else {
        7
    }
}

/// The largest useful crew: one worker for each patch of floor around the step's elements.
fn crew(parts: &[&Measured], area_per_worker: f64) -> u32 {
    let grown = |min: f64, max: f64| max - min + 2.0 * WORKING_MARGIN;
    let around: f64 = (parts.iter())
        .map(|part| {
            let Element { min, max, .. } = &part.element;
            grown(min[0], max[0]) * grown(min[2], max[2])
        })
        .sum();
    let edge = |axis: usize| {
        let low = (parts.iter()).map(|part| part.element.min[axis]);
        let high = (parts.iter()).map(|part| part.element.max[axis]);
        grown(low.fold(f64::MAX, f64::min), high.fold(f64::MIN, f64::max))
    };
    let area = around.min(edge(0) * edge(2));
    ((area / area_per_worker).round() as u32).max(2)
}

/// How a step's work ends: what later steps wait for, and for how long.
#[derive(Clone, Copy)]
struct Ending {
    job: usize,
    /// None for work that nothing is built on, such as plaster.
    build: Option<u32>,
    finish: u32,
}

pub fn estimate(
    parts: Vec<Measured>,
    settings: Settings,
    labour: &Labour,
) -> Result<Estimate, String> {
    settings.validate()?;
    sequence::validate(parts.iter().map(|part| &part.element))?;
    if let Some(part) = parts.iter().find(|part| {
        let layers = part.layers.iter().map(|layer| layer.thickness);
        let amounts = [
            part.volume,
            part.side,
            part.top,
            part.opening.unwrap_or(0.0),
        ];
        layers.chain(amounts).any(|amount| amount < 0.0)
    }) {
        let id = part.element.id;
        return Err(format!("Element {id} has a quantity below zero."));
    }

    let order = sequence::sequence(parts.iter().map(|part| &part.element).collect());
    let by_id: BTreeMap<u32, &Measured> =
        parts.iter().map(|part| (part.element.id, part)).collect();
    let context = Context {
        settings: &settings,
        modelled_steel: (parts.iter())
            .any(|part| sequence::kind(&part.element) == Kind::Reinforcement),
        on_ground: ground_slabs(&parts),
    };

    let mut jobs: Vec<Job> = Vec::new();
    let mut activities: Vec<Activity> = Vec::new();
    let mut endings: Vec<Vec<Ending>> = Vec::new();
    let mut untimed: BTreeMap<(Reason, String, Option<String>), Vec<u32>> = BTreeMap::new();
    let mut timed = BTreeSet::new();
    for (index, step) in order.steps.iter().enumerate() {
        let members: Vec<&Measured> = step.ids.iter().map(|id| by_id[id]).collect();
        let mut totals: BTreeMap<Task, f64> = BTreeMap::new();
        let mut prop_days = 0;
        for part in &members {
            let Takeoff {
                tasks,
                untimed: gaps,
            } = take_off(part, &context);
            let (id, class) = (part.element.id, &part.element.class);
            for (reason, material) in gaps {
                let key = (reason, class.clone(), material);
                untimed.entry(key).or_default().push(id);
            }
            for (task, quantity) in tasks {
                if !labour.figures.contains_key(&task) {
                    let name = Some(format!("{task:?}"));
                    let key = (Reason::NoFigure, class.clone(), name);
                    untimed.entry(key).or_default().push(id);
                } else if quantity > 0.0 {
                    *totals.entry(task).or_default() += quantity;
                    timed.insert(id);
                    let hangs = matches!(step.kind, Kind::Beams | Kind::Slabs);
                    if task == Task::Concrete && hangs && !context.on_ground.contains(&id) {
                        prop_days = prop_days.max(props(part));
                    }
                }
            }
        }

        let before: Vec<Ending> = (step.after.iter())
            .flat_map(|&i| endings[i].clone())
            .collect();
        let entry: Vec<(usize, u32)> = (before.iter())
            .filter_map(|ending| match step.kind {
                Kind::Finishes | Kind::Fitout => Some((ending.job, ending.finish)),
                _ => Some((ending.job, ending.build?)),
            })
            .collect();
        let size = crew(&members, settings.area_per_worker);
        let slab = matches!(step.kind, Kind::Beams | Kind::Slabs);
        let mut ends: Vec<Ending> = Vec::new();
        // Adds a task after the given ones and returns what the next task in line waits for.
        let mut add = |task: Task, after: &[(usize, u32)], build: Option<u32>, finish: u32| {
            let Some(&quantity) = totals.get(&task) else {
                return after.to_vec();
            };
            let worker_days = quantity * labour.figures[&task].worker_days;
            jobs.push(Job {
                worker_days,
                crew: size,
                after: after.to_vec(),
            });
            activities.push(Activity {
                step: index,
                task,
                quantity,
                unit: task.unit(),
                worker_days,
                crew: size,
                start: 0,
                end: 0,
                wait: build.unwrap_or(0),
                finish_wait: finish,
                short_of_workers: false,
            });
            let job = jobs.len() - 1;
            ends.push(Ending { job, build, finish });
            vec![(job, 0)]
        };

        let forms = [
            Task::FoundationFormwork,
            Task::WallFormwork,
            Task::ColumnFormwork,
            Task::BeamFormwork,
            Task::SlabFormwork,
            Task::StairFormwork,
        ];
        let mut ready = entry.clone();
        // Upright steel is tied before its forms close. Slab and beam steel lies in its forms.
        if step.kind == Kind::Walls {
            ready = add(Task::Reinforcement, &ready, Some(0), 0);
        }
        let formed: Vec<(usize, u32)> = (forms.iter())
            .filter(|form| totals.contains_key(form))
            .flat_map(|&form| add(form, &ready, Some(0), 0))
            .collect();
        if !formed.is_empty() {
            ready = formed;
        }
        if step.kind != Kind::Walls {
            ready = add(Task::Reinforcement, &ready, Some(0), 0);
        }
        let build = if slab {
            settings.days_before_building_on_slab
        } else {
            SIDE_FORMS
        };
        add(Task::Concrete, &ready, Some(build), CURING.max(prop_days));

        add(Task::Steelwork, &entry, Some(0), 0);
        let mut laid = add(Task::Brickwork, &entry, Some(0), 0);
        laid.extend(add(Task::Blockwork, &entry, Some(0), 0));
        add(Task::Partition, &laid, Some(0), 0);
        let dry = |after: Vec<(usize, u32)>| -> Vec<(usize, u32)> {
            (after.into_iter())
                .map(|(job, _)| (job, settings.drying_days))
                .collect()
        };
        let plastered = add(Task::Plaster, &dry(laid), None, settings.drying_days);
        add(Task::Paint, &dry(plastered), None, 0);
        let framed = add(Task::DoorFrame, &entry, Some(0), 0);
        add(Task::Door, &framed, Some(0), 0);
        let hung = add(Task::Ceiling, &entry, None, 0);
        add(Task::Tiling, &hung, None, 0);
        add(Task::WoodFlooring, &hung, None, 0);

        // A step without time of its own passes its waits on.
        endings.push(if ends.is_empty() { before } else { ends });
    }

    let plan = schedule::plan(
        &jobs,
        settings.workers,
        MOST_WORKERS,
        settings.days_per_week,
    );
    for (activity, slot) in activities.iter_mut().zip(&plan.slots) {
        activity.start = slot.start;
        activity.end = slot.end;
        activity.short_of_workers = slot.short_of_workers;
    }
    Ok(Estimate {
        days: plan.days,
        steps: order.steps,
        activities,
        untimed: (untimed.into_iter())
            .map(|((reason, class, material), ids)| Untimed {
                reason,
                class,
                material,
                ids,
            })
            .collect(),
        timed: timed.len(),
        elements: parts.len(),
        figures: labour.figures.clone(),
        labour_version: labour.version.clone(),
        rules_version: env!("CARGO_PKG_VERSION"),
        settings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABOUR: &str = "task,unit,worker_days,source
foundation_formwork,m2,0.2,Test
wall_formwork,m2,0.6,Test
column_formwork,m2,0.6,Test
slab_formwork,m2,0.5,Test
reinforcement,kg,0.02,Test
concrete,m3,3,Test
steelwork,kg,0.02,Test
blockwork,m3,2,Test
partition,m2,0.8,Test
plaster,m2,0.2,Test
paint,m2,0.1,Test
door_frame,each,1,Test
door,m2,0.5,Test
tiling,m2,0.4,Test
";

    fn part(
        id: u32,
        class: &str,
        min: [f64; 3],
        max: [f64; 3],
        layers: &[(&str, f64)],
    ) -> Measured {
        let [x, y, z] = [0, 1, 2].map(|axis| max[axis] - min[axis]);
        Measured {
            element: Element {
                id,
                class: class.into(),
                storey: Some(1),
                facade: false,
                min,
                max,
            },
            volume: x * y * z,
            side: 2.0 * (x + z) * y,
            top: x * z,
            opening: None,
            layers: (layers.iter())
                .map(|&(material, thickness)| Layer {
                    material: material.into(),
                    thickness,
                })
                .collect(),
        }
    }

    fn run(parts: Vec<Measured>) -> Estimate {
        let labour = Labour::parse(LABOUR).unwrap();
        estimate(parts, Settings::default(), &labour).unwrap()
    }

    fn quantity(result: &Estimate, task: Task) -> f64 {
        let same = result
            .activities
            .iter()
            .filter(|activity| activity.task == task);
        same.map(|activity| activity.quantity).sum()
    }

    fn find(result: &Estimate, task: Task) -> &Activity {
        let mut all = result.activities.iter();
        all.find(|activity| activity.task == task).unwrap()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn a_poured_wall_matches_a_hand_calculation() {
        // 5 m long, 3 m high, 0.2 m thick.
        let wall = part(
            1,
            "IfcWall",
            [0.0; 3],
            [5.0, 3.0, 0.2],
            &[("Concrete", 0.2)],
        );
        let result = run(vec![wall]);
        assert!(close(quantity(&result, Task::Concrete), 3.0));
        assert!(close(quantity(&result, Task::Reinforcement), 300.0));
        assert!(close(quantity(&result, Task::WallFormwork), 31.2));
        // 300 x 0.02 + 31.2 x 0.6 + 3 x 3 = 33.72 worker-days.
        let total: f64 = result
            .activities
            .iter()
            .map(|activity| activity.worker_days)
            .sum();
        assert!(close(total, 33.72));
        assert_eq!(find(&result, Task::Reinforcement).start, 0);
        assert!(find(&result, Task::Concrete).start >= find(&result, Task::WallFormwork).end);
    }

    #[test]
    fn a_raised_slab_needs_props_and_a_ground_slab_does_not() {
        let concrete = &[("Concrete", 0.2)];
        let ground = part(1, "IfcSlab", [0.0, 0.0, 0.0], [6.0, 0.2, 5.0], concrete);
        let wall = part(2, "IfcWall", [0.0, 0.2, 0.0], [6.0, 3.0, 0.2], concrete);
        let raised = part(3, "IfcSlab", [0.0, 3.0, 0.0], [6.0, 3.2, 5.0], concrete);
        let result = run(vec![ground, wall, raised]);
        assert!(close(quantity(&result, Task::FoundationFormwork), 4.4));
        assert!(close(quantity(&result, Task::SlabFormwork), 34.4));
        let slabs: Vec<&Activity> = (result.activities.iter())
            .filter(|activity| activity.task == Task::Concrete && activity.wait == 3)
            .collect();
        assert_eq!(slabs[0].finish_wait, 7);
        assert_eq!(slabs[1].finish_wait, 14);
        // The wall waits three days on the ground slab.
        let wall_start = find(&result, Task::WallFormwork).start;
        assert!(wall_start >= slabs[0].end + 3);
    }

    #[test]
    fn a_balcony_on_beams_is_not_on_the_ground() {
        let concrete = &[("Concrete", 0.2)];
        let result = run(vec![
            part(1, "IfcSlab", [0.0, 0.0, 0.0], [6.0, 0.2, 5.0], concrete),
            part(2, "IfcColumn", [6.0, 0.0, 0.0], [6.3, 2.7, 0.3], concrete),
            part(3, "IfcBeam", [6.0, 2.7, 0.0], [6.3, 3.0, 5.0], concrete),
            part(4, "IfcSlab", [6.0, 3.0, 0.0], [8.0, 3.2, 5.0], concrete),
        ]);
        assert!(close(quantity(&result, Task::FoundationFormwork), 4.4));
        assert!(close(quantity(&result, Task::SlabFormwork), 12.8));
    }

    #[test]
    fn a_corner_balcony_is_compared_by_its_own_area() {
        let concrete = &[("Concrete", 0.2)];
        let ground = part(1, "IfcSlab", [0.0, 0.0, 0.0], [8.0, 0.2, 8.0], concrete);
        // An L shape around the corner: its box is 16 m2 but the slab is only 7 m2.
        let mut balcony = part(2, "IfcSlab", [6.0, 3.0, 6.0], [10.0, 3.2, 10.0], concrete);
        balcony.top = 7.0;
        assert_eq!(ground_slabs(&[ground, balcony]), BTreeSet::from([1]));
    }

    #[test]
    fn floor_finishes_wait_for_the_props_above() {
        let concrete = &[("Concrete", 0.2)];
        let mut parts = vec![
            part(1, "IfcSlab", [0.0, 0.0, 0.0], [6.0, 0.2, 5.0], concrete),
            part(2, "IfcWall", [0.0, 0.2, 0.0], [6.0, 3.0, 0.2], concrete),
            part(3, "IfcSlab", [0.0, 3.0, 0.0], [6.0, 3.2, 5.0], concrete),
            part(
                4,
                "IfcSlab",
                [0.0, 0.2, 0.0],
                [6.0, 0.22, 5.0],
                &[("Ceramic Tile", 0.02)],
            ),
        ];
        parts[2].element.storey = Some(2);
        let result = run(parts);
        let above = (result.activities.iter())
            .rfind(|activity| activity.task == Task::Concrete)
            .unwrap();
        assert!(close(quantity(&result, Task::Tiling), 30.0));
        assert!(find(&result, Task::Tiling).start >= above.end + 14);
    }

    #[test]
    fn bare_masonry_gets_plaster_and_paint_after_drying() {
        let bare = &[("Masonry - Concrete Block", 0.2)];
        let result = run(vec![part(1, "IfcWall", [0.0; 3], [5.0, 3.0, 0.2], bare)]);
        assert!(close(quantity(&result, Task::Blockwork), 3.0));
        assert!(close(quantity(&result, Task::Plaster), 30.0));
        let [laid, plaster, paint] =
            [Task::Blockwork, Task::Plaster, Task::Paint].map(|task| find(&result, task));
        assert!(plaster.start >= laid.end + 7);
        assert!(paint.start >= plaster.end + 7);
    }

    #[test]
    fn layers_share_the_measured_volume_and_a_lining_counts_as_half_a_partition() {
        let layers = &[
            ("Masonry - Concrete Block", 0.2),
            ("Misc. Air Layers - Air Space", 0.05),
            ("Metal - Stud Layer", 0.04),
            ("Plasterboard", 0.01),
        ];
        let result = run(vec![part(1, "IfcWall", [0.0; 3], [5.0, 3.0, 0.3], layers)]);
        assert!(close(quantity(&result, Task::Blockwork), 3.0));
        assert!(close(quantity(&result, Task::Partition), 7.5));
        assert_eq!(quantity(&result, Task::Plaster), 0.0);
        assert!(result.untimed.is_empty());
    }

    #[test]
    fn steel_is_weighed_and_modelled_reinforcement_replaces_the_assumed_steel() {
        let result = run(vec![
            part(
                1,
                "IfcColumn",
                [0.0; 3],
                [0.1, 3.0, 0.1],
                &[("Metal - Steel", 0.0)],
            ),
            part(
                2,
                "IfcFooting",
                [0.0, -0.5, 0.0],
                [1.0, 0.0, 1.0],
                &[("Concrete", 0.0)],
            ),
            part(
                3,
                "IfcReinforcingBar",
                [0.0, -0.4, 0.0],
                [1.0, -0.39, 0.01],
                &[],
            ),
        ]);
        assert!(close(quantity(&result, Task::Steelwork), 0.03 * 7850.0));
        assert!(close(
            quantity(&result, Task::Reinforcement),
            0.0001 * 7850.0
        ));
    }

    #[test]
    fn lists_what_it_cannot_time() {
        let box_at = |id, class, layers| part(id, class, [0.0; 3], [1.0, 3.0, 0.2], layers);
        let result = run(vec![
            box_at(1, "IfcWall", &[]),
            box_at(2, "IfcWall", &[("Default Wall", 0.2)]),
            box_at(3, "IfcFurnishingElement", &[("Wood - Teak", 0.0)]),
            box_at(4, "IfcWall", &[("Masonry - Brick", 0.2)]),
        ]);
        let reasons: Vec<(Reason, &[u32])> = (result.untimed.iter())
            .map(|gap| (gap.reason, gap.ids.as_slice()))
            .collect();
        assert!(reasons.contains(&(Reason::NoMaterial, &[1])));
        assert!(reasons.contains(&(Reason::NotRecognised, &[2])));
        assert!(reasons.contains(&(Reason::NoFigure, &[3])));
        assert!(reasons.contains(&(Reason::NoFigure, &[4])));
        assert_eq!((result.timed, result.elements), (1, 4));
    }

    #[test]
    fn waits_pass_through_steps_without_time() {
        let concrete = &[("Concrete", 0.2)];
        let result = run(vec![
            part(1, "IfcFooting", [0.0, -0.5, 0.0], [5.0, 0.0, 1.0], concrete),
            part(
                2,
                "IfcWall",
                [0.0, 0.0, 0.0],
                [5.0, 3.0, 0.2],
                &[("Mystery", 0.2)],
            ),
            part(3, "IfcSlab", [0.0, 3.0, 0.0], [5.0, 3.2, 5.0], concrete),
        ]);
        let poured = find(&result, Task::Concrete);
        let slab = (result.activities.iter())
            .find(|activity| activity.step == 2)
            .unwrap();
        assert!(slab.start > poured.end);
    }

    #[test]
    fn more_workers_never_take_longer_and_the_order_of_elements_does_not_matter() {
        let parts = || -> Vec<Measured> {
            (0..12)
                .map(|i| {
                    let x = f64::from(i % 4) * 6.0;
                    let y = f64::from(i / 4) * 3.0;
                    part(
                        i,
                        "IfcColumn",
                        [x, y, 0.0],
                        [x + 0.4, y + 3.0, 0.4],
                        &[("Concrete", 0.0)],
                    )
                })
                .collect()
        };
        let result = run(parts());
        assert!(result.days.is_sorted_by(|fewer, more| fewer >= more));
        let mut reversed = parts();
        reversed.reverse();
        let same = |estimate: &Estimate| serde_json::to_string(estimate).unwrap();
        assert_eq!(same(&result), same(&run(reversed)));
    }

    #[test]
    fn explains_bad_input() {
        let labour = Labour::default();
        let wall = || part(1, "IfcWall", [0.0; 3], [5.0, 3.0, 0.2], &[]);
        let error = |parts, settings| estimate(parts, settings, &labour).err().unwrap();
        let mut negative = wall();
        negative.volume = -1.0;
        assert!(error(vec![negative], Settings::default()).contains("below zero"));
        let idle = Settings {
            workers: 0,
            ..Settings::default()
        };
        assert!(error(vec![wall()], idle).contains("Workers"));
        let long = Settings {
            days_per_week: 8,
            ..Settings::default()
        };
        assert!(error(vec![wall()], long).contains("per week"));
    }
}
