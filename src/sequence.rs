use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Boxes this close, in metres, are treated as touching.
const CONTACT: f64 = 0.1;
/// Faces this close, in metres, mean one part sits on the other.
const SEAT: f64 = 0.05;
/// Heights within this band count as the same level.
const LEVEL: f64 = 0.25;
/// Frame parts this close to the lowest one stand on the ground.
const GROUND: f64 = 0.5;
/// A slab thinner than this is a floor finish.
const FINISH_THICKNESS: f64 = 0.08;
/// The viewer's own limit.
const MAX_ELEMENTS: usize = 100_000;

#[derive(Deserialize)]
pub struct Element {
    pub id: u32,
    pub class: String,
    pub storey: Option<u32>,
    /// Part of a curtain wall.
    pub facade: bool,
    /// Bounding box in metres, with Y up.
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// Declared in build order. Everything up to `Slabs` is the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Foundations,
    Reinforcement,
    Walls,
    Beams,
    Slabs,
    Openings,
    Finishes,
    Fitout,
}

#[derive(Serialize)]
pub struct Step {
    pub kind: Kind,
    pub storey: Option<u32>,
    pub ids: Vec<u32>,
    /// Earlier steps this one waits for.
    pub after: Vec<usize>,
}

#[derive(Serialize)]
pub struct Sequence {
    pub steps: Vec<Step>,
    /// Frame parts that touch nothing built before them.
    pub unconnected: Vec<u32>,
}

pub fn kind(element: &Element) -> Kind {
    if element.facade {
        return Kind::Openings;
    }
    let class = element
        .class
        .trim_end_matches("StandardCase")
        .trim_end_matches("ElementedCase");
    match class {
        "IfcFooting" | "IfcPile" => Kind::Foundations,
        "IfcReinforcingBar" | "IfcReinforcingMesh" => Kind::Reinforcement,
        "IfcColumn" | "IfcWall" => Kind::Walls,
        "IfcBeam" | "IfcMember" | "IfcStair" | "IfcStairFlight" | "IfcRamp" | "IfcRampFlight" => {
            Kind::Beams
        }
        "IfcSlab" if element.max[1] - element.min[1] < FINISH_THICKNESS => Kind::Finishes,
        "IfcSlab" | "IfcRoof" | "IfcPlate" => Kind::Slabs,
        "IfcDoor" | "IfcWindow" | "IfcCurtainWall" => Kind::Openings,
        "IfcCovering" | "IfcRailing" => Kind::Finishes,
        _ => Kind::Fitout,
    }
}

pub fn validate<'a>(elements: impl IntoIterator<Item = &'a Element>) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for element in elements {
        if !ids.insert(element.id) {
            return Err(format!("Element {} is listed twice.", element.id));
        }
        if (0..3).any(|axis| element.min[axis] > element.max[axis]) {
            return Err(format!("Element {} has an inverted box.", element.id));
        }
    }
    match ids.len() {
        0 => Err("The model has no elements.".into()),
        count if count > MAX_ELEMENTS => {
            Err(format!("The model has more than {MAX_ELEMENTS} elements."))
        }
        _ => Ok(()),
    }
}

pub fn sequence(mut elements: Vec<&Element>) -> Sequence {
    // The same model must give the same order, however the elements arrive.
    elements.sort_by_key(|element| element.id);
    let (frame, rest): (Vec<&Element>, Vec<&Element>) = elements
        .iter()
        .partition(|element| kind(element) <= Kind::Slabs);
    let mut result = grow(&frame);

    // Everything else follows the whole frame, so walls always precede their doors.
    let frame_steps = result.steps.len();
    let heights = storey_heights(&elements);
    let mut groups: BTreeMap<(Kind, i64, Option<u32>), Vec<u32>> = BTreeMap::new();
    for element in rest {
        let key = (kind(element), heights[&element.storey], element.storey);
        groups.entry(key).or_default().push(element.id);
    }
    for ((kind, height, storey), ids) in groups {
        // Ceilings and floor finishes also wait for the floor above them.
        let overhead = result.steps[..frame_steps]
            .iter()
            .filter(|step| matches!(step.kind, Kind::Beams | Kind::Slabs))
            .map(|step| heights[&step.storey])
            .filter(|&above| kind == Kind::Finishes && above > height)
            .min();
        let mut after: Vec<usize> = (0..result.steps.len())
            .filter(|&i| {
                let step = &result.steps[i];
                (step.storey == storey && step.kind < kind)
                    || (matches!(step.kind, Kind::Beams | Kind::Slabs)
                        && Some(heights[&step.storey]) == overhead)
            })
            .collect();
        if after.is_empty() {
            after = (0..frame_steps).collect();
        }
        result.steps.push(Step {
            kind,
            storey,
            ids,
            after,
        });
    }
    result
}

/// Where a frame part sorts. Beams and slabs count at their top, because they form the floor
/// at that level. Columns and walls count at their bottom, so they follow the floor they stand on.
/// Reinforcement goes in first, before the concrete around it.
fn priority(part: &Element) -> (i64, u8) {
    let (height, rank) = match kind(part) {
        Kind::Reinforcement => (part.min[1], 0),
        Kind::Beams => (part.max[1], 2),
        Kind::Slabs => (part.max[1], 3),
        Kind::Walls => (part.min[1], 4),
        _ => (part.min[1], 1),
    };
    ((height / LEVEL).round() as i64, rank)
}

/// `part` sits on `below`: their faces meet and their footprints overlap.
/// `below` must also start lower, so parts can never end up waiting for each other.
pub fn rests_on(part: &Element, below: &Element) -> bool {
    (part.min[1] - below.max[1]).abs() <= SEAT
        && below.min[1] < part.min[1]
        && [0, 2].into_iter().all(|axis| {
            part.max[axis].min(below.max[axis]) - part.min[axis].max(below.min[axis]) >= SEAT
        })
}

/// Grows the frame from the ground. A part is ready once it touches a built one and everything
/// it sits on is built. Of the ready parts, the one that sorts lowest is built next.
fn grow(parts: &[&Element]) -> Sequence {
    type Queue = BTreeSet<((i64, u8), Option<u32>, usize)>;
    let near = neighbours(parts);
    let entry = |i: usize| (priority(parts[i]), parts[i].storey, i);
    let mut waiting: Vec<usize> = (0..parts.len())
        .map(|i| {
            let supports = near[i].iter().filter(|&&j| rests_on(parts[i], parts[j]));
            supports.count()
        })
        .collect();

    let lowest = parts
        .iter()
        .map(|part| part.min[1])
        .fold(f64::INFINITY, f64::min);
    let grounded =
        |i: usize| kind(parts[i]) == Kind::Foundations || parts[i].min[1] <= lowest + GROUND;
    // `blocked` holds parts that have been reached but still wait for a support.
    let (mut ready, mut blocked): (Queue, Queue) = (0..parts.len())
        .filter(|&i| grounded(i))
        .map(entry)
        .partition(|&(.., i)| waiting[i] == 0);
    let mut bottom_up: Vec<usize> = (0..parts.len()).collect();
    bottom_up.sort_by(|&a, &b| parts[a].min[1].total_cmp(&parts[b].min[1]));
    let mut bottom_up = bottom_up.into_iter();

    let mut built = vec![false; parts.len()];
    let mut touched = vec![false; parts.len()];
    let mut step_of = vec![0; parts.len()];
    let mut steps: Vec<Step> = Vec::new();
    let mut unconnected = Vec::new();
    loop {
        // When a blocked part's turn comes and nothing reaches its support, build that now,
        // or the part and all above it would be left to the end.
        let stuck = blocked
            .first()
            .filter(|&part| ready.first().is_none_or(|next| part < next))
            .map(|&(.., mut i)| {
                while let Some(&below) = near[i]
                    .iter()
                    .find(|&&j| !built[j] && rests_on(parts[i], parts[j]))
                {
                    i = below;
                }
                i
            })
            .filter(|&i| !ready.contains(&entry(i)));
        let next = stuck
            .or_else(|| ready.first().map(|&(.., i)| i))
            .or_else(|| bottom_up.find(|&i| !built[i]));
        let Some(i) = next else {
            break;
        };
        ready.remove(&entry(i));
        blocked.remove(&entry(i));

        built[i] = true;
        let (kind, storey, id) = (kind(parts[i]), parts[i].storey, parts[i].id);
        if (steps.last()).is_none_or(|step| step.kind != kind || step.storey != storey) {
            steps.push(Step {
                kind,
                storey,
                ids: Vec::new(),
                after: Vec::new(),
            });
        }
        step_of[i] = steps.len() - 1;
        let step = &mut steps[step_of[i]];
        step.ids.push(id);
        let mut before = near[i].clone();
        if !touched[i] && !grounded(i) {
            // Nothing shows what holds this part up, so it waits for everything lower.
            unconnected.push(id);
            before = (0..parts.len())
                .filter(|&j| parts[j].min[1] < parts[i].min[1])
                .collect();
        }
        for j in before {
            if built[j] && step_of[j] != step_of[i] && !step.after.contains(&step_of[j]) {
                step.after.push(step_of[j]);
            }
        }
        for &j in &near[i] {
            touched[j] = true;
            if rests_on(parts[j], parts[i]) {
                waiting[j] -= 1;
            }
            if built[j] {
                continue;
            }
            if waiting[j] == 0 {
                blocked.remove(&entry(j));
                ready.insert(entry(j));
            } else {
                blocked.insert(entry(j));
            }
        }
    }
    Sequence { steps, unconnected }
}

/// Sweeps along X so that only elements overlapping on that axis are compared.
fn neighbours(parts: &[&Element]) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|&a, &b| parts[a].min[0].total_cmp(&parts[b].min[0]));
    let mut near = vec![Vec::new(); parts.len()];
    for (n, &a) in order.iter().enumerate() {
        for &b in order[n + 1..]
            .iter()
            .take_while(|&&b| parts[b].min[0] <= parts[a].max[0] + CONTACT)
        {
            let touching = (0..3).all(|axis| {
                parts[a].min[axis] <= parts[b].max[axis] + CONTACT
                    && parts[b].min[axis] <= parts[a].max[axis] + CONTACT
            });
            if touching {
                near[a].push(b);
                near[b].push(a);
            }
        }
    }
    near
}

/// Each storey's typical bottom height in millimetres. The median ignores misfiled elements.
fn storey_heights(elements: &[&Element]) -> BTreeMap<Option<u32>, i64> {
    let mut bottoms: BTreeMap<Option<u32>, Vec<f64>> = BTreeMap::new();
    for element in elements {
        bottoms
            .entry(element.storey)
            .or_default()
            .push(element.min[1]);
    }
    bottoms
        .into_iter()
        .map(|(storey, mut heights)| {
            heights.sort_by(f64::total_cmp);
            (storey, (heights[heights.len() / 2] * 1000.0).round() as i64)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sequence(elements: Vec<Element>) -> Sequence {
        super::sequence(elements.iter().collect())
    }

    fn element(id: u32, class: &str, bottom: f64, top: f64) -> Element {
        Element {
            id,
            class: class.into(),
            storey: Some(1),
            facade: false,
            min: [0.0, bottom, 0.0],
            max: [1.0, top, 1.0],
        }
    }

    fn order(result: &Sequence) -> Vec<u32> {
        result
            .steps
            .iter()
            .flat_map(|step| step.ids.clone())
            .collect()
    }

    #[test]
    fn builds_the_frame_from_the_ground_up() {
        let result = sequence(vec![
            element(1, "IfcColumn", 3.2, 6.0),
            element(2, "IfcSlab", 3.0, 3.2),
            element(3, "IfcBeam", 2.6, 3.0),
            element(4, "IfcColumn", 0.0, 2.6),
            element(5, "IfcFooting", -1.0, 0.0),
        ]);
        assert_eq!(order(&result), [5, 4, 3, 2, 1]);
        assert!(result.unconnected.is_empty());
    }

    #[test]
    fn lays_a_floor_before_the_walls_standing_on_it() {
        let upper = |id, class, bottom, top| Element {
            storey: Some(2),
            ..element(id, class, bottom, top)
        };
        let result = sequence(vec![
            element(1, "IfcWall", 0.0, 3.0),
            upper(2, "IfcSlab", 3.0, 3.2),
            upper(3, "IfcWall", 3.2, 6.0),
            // Starts below the floor, and must not bring the other upper walls with it.
            upper(4, "IfcWall", 2.7, 3.2),
        ]);
        assert_eq!(order(&result), [1, 4, 2, 3]);
    }

    #[test]
    fn waits_for_everything_a_part_sits_on() {
        let column = |id, x, bottom| Element {
            min: [x, bottom, 0.0],
            max: [x + 1.0, 3.0, 1.0],
            ..element(id, "IfcColumn", bottom, 3.0)
        };
        let slab = Element {
            max: [6.0, 3.2, 1.0],
            ..element(2, "IfcSlab", 3.0, 3.2)
        };
        // The second column touches only the slab, which used to be built before it.
        let result = sequence(vec![column(1, 0.0, 0.0), slab, column(3, 5.0, 1.0)]);
        assert_eq!(order(&result), [1, 3, 2]);
        assert_eq!(result.unconnected, [3]);
    }

    #[test]
    fn does_not_hold_a_floor_back_for_a_support_nothing_reaches() {
        let column = |id, x, bottom, top| Element {
            min: [x, bottom, 0.0],
            max: [x + 1.0, top, 1.0],
            ..element(id, "IfcColumn", bottom, top)
        };
        let slab = Element {
            max: [6.0, 3.2, 1.0],
            ..element(2, "IfcSlab", 3.0, 3.2)
        };
        let result = sequence(vec![
            column(1, 0.0, 0.0, 3.0),
            slab,
            column(3, 5.0, 1.0, 3.0),
            // A separate tower, taller than the slab.
            column(4, 20.0, 0.0, 6.0),
            column(5, 20.0, 6.0, 9.0),
        ]);
        assert_eq!(order(&result), [1, 4, 3, 2, 5]);
    }

    #[test]
    fn places_reinforcement_before_the_footing_on_it() {
        let result = sequence(vec![
            element(1, "IfcFooting", -1.0, 0.0),
            element(2, "IfcReinforcingBar", -4.0, -1.0),
            element(3, "IfcPile", -5.0, -1.0),
        ]);
        assert_eq!(order(&result), [3, 2, 1]);
    }

    #[test]
    fn follows_the_frame_with_openings_finishes_and_fitout() {
        let mut glass = element(5, "IfcPlate", 0.0, 2.0);
        glass.facade = true;
        let result = sequence(vec![
            element(1, "IfcFurnishingElement", 0.0, 1.0),
            element(2, "IfcDoor", 0.0, 2.1),
            element(3, "IfcSlab", 0.0, 0.02),
            element(4, "IfcWallStandardCase", 0.0, 3.0),
            glass,
        ]);
        assert_eq!(order(&result), [4, 2, 5, 3, 1]);
    }

    #[test]
    fn keeps_and_reports_parts_that_touch_nothing() {
        let result = sequence(vec![
            element(1, "IfcBeam", 8.0, 8.5),
            element(2, "IfcColumn", 0.0, 3.0),
        ]);
        assert_eq!(order(&result), [2, 1]);
        assert_eq!(result.unconnected, [1]);
    }

    #[test]
    fn accepts_a_model_without_a_frame() {
        let result = sequence(vec![element(1, "IfcFlowSegment", 2.0, 2.2)]);
        assert_eq!(order(&result), [1]);
        assert!(result.unconnected.is_empty());
    }

    #[test]
    fn says_what_each_step_waits_for() {
        let on = |storey, id, class, bottom, top| Element {
            storey: Some(storey),
            ..element(id, class, bottom, top)
        };
        let floating = on(4, 8, "IfcMember", 5.0, 6.0);
        let mut tower = on(3, 9, "IfcColumn", 0.0, 4.0);
        (tower.min[0], tower.max[0]) = (50.0, 51.0);
        let result = sequence(vec![
            on(1, 1, "IfcWall", 0.0, 3.0),
            on(2, 2, "IfcSlab", 3.0, 3.2),
            on(1, 3, "IfcDoor", 0.0, 2.1),
            on(1, 4, "IfcCovering", 2.8, 2.9),
            floating,
            tower,
        ]);
        let after = |id: u32| {
            let step = result.steps.iter().find(|step| step.ids.contains(&id));
            let waits = &step.unwrap().after;
            let mut ids: Vec<u32> = (waits.iter())
                .flat_map(|&i| result.steps[i].ids.clone())
                .collect();
            ids.sort();
            ids
        };
        assert_eq!(after(2), [1]);
        assert_eq!(after(3), [1]);
        assert_eq!(after(4), [1, 2, 3]);
        assert!(after(9).is_empty());
        assert_eq!(after(8), [1, 2, 9]);
    }

    #[test]
    fn rejects_bad_elements() {
        let good = element(1, "IfcWall", 0.0, 3.0);
        assert!(validate([&good]).is_ok());
        assert!(validate([]).unwrap_err().contains("no elements"));
        assert!(validate([&good, &good]).unwrap_err().contains("twice"));
        let inverted = element(2, "IfcWall", 3.0, 0.0);
        assert!(validate([&inverted]).unwrap_err().contains("inverted"));
    }
}
