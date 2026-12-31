/// A piece of work. `after` lists earlier jobs and the calendar days to wait once each ends.
pub struct Job {
    pub worker_days: f64,
    pub crew: u32,
    pub after: Vec<(usize, u32)>,
}

/// Calendar days counted from the start. `end` is the first day after the work.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slot {
    pub start: u32,
    pub end: u32,
    /// More workers would have been useful on at least one day.
    pub short_of_workers: bool,
}

pub struct Plan {
    /// Days to finish with 1, 2, 3... workers.
    pub days: Vec<u32>,
    /// The schedule for the number of workers asked for.
    pub slots: Vec<Slot>,
}

/// Works out every number of workers up to `most`. Leaving someone idle is always allowed, so a
/// larger team keeps the best plan of any smaller one and can never take longer.
pub fn plan(jobs: &[Job], workers: u32, most: u32, days_per_week: u32) -> Plan {
    let order = most_urgent_first(jobs);
    let mut days = Vec::new();
    let mut chosen = Vec::new();
    let mut best = u32::MAX;
    for team in 1..=most.max(workers) {
        let slots = run(jobs, &order, team, days_per_week);
        let finish = slots.iter().map(|slot| slot.end).max().unwrap_or(0);
        if finish < best {
            best = finish;
            if team <= workers {
                chosen = slots;
            }
        }
        days.push(best);
    }
    Plan {
        days,
        slots: chosen,
    }
}

/// Longest remaining chain of work and waiting, assuming full crews.
fn most_urgent_first(jobs: &[Job]) -> Vec<usize> {
    let mut chain: Vec<f64> = (jobs.iter())
        .map(|job| job.worker_days / f64::from(job.crew))
        .collect();
    for i in (0..jobs.len()).rev() {
        for &(before, wait) in &jobs[i].after {
            let own = jobs[before].worker_days / f64::from(jobs[before].crew);
            chain[before] = chain[before].max(own + f64::from(wait) + chain[i]);
        }
    }
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by(|&a, &b| chain[b].total_cmp(&chain[a]).then(a.cmp(&b)));
    order
}

/// Workers go to the most urgent work each day. Nothing changes between events, so it jumps from
/// one to the next: a job finishing, a job starting to run down, or a wait ending.
fn run(jobs: &[Job], order: &[usize], workers: u32, days_per_week: u32) -> Vec<Slot> {
    let works = |day: u32| day % 7 < days_per_week;
    let mut followers = vec![Vec::new(); jobs.len()];
    let mut blocked: Vec<usize> = jobs.iter().map(|job| job.after.len()).collect();
    for (i, job) in jobs.iter().enumerate() {
        for &(before, wait) in &job.after {
            followers[before].push((i, wait));
        }
    }
    let mut ready = vec![0; jobs.len()];
    let mut left: Vec<f64> = jobs.iter().map(|job| job.worker_days).collect();
    let mut slots = vec![Slot::default(); jobs.len()];
    let mut open: Vec<usize> = order.to_vec();
    let mut day = 0;
    while !open.is_empty() {
        while !works(day) {
            day += 1;
        }
        let mut free = workers;
        let mut crews = Vec::new();
        let mut run_days = u32::MAX;
        let mut next_ready = u32::MAX;
        // Nobody walks away from half-done work, so whatever has started keeps its workers.
        let (started_jobs, fresh): (Vec<usize>, Vec<usize>) = (open.iter())
            .filter(|&&i| blocked[i] == 0)
            .partition(|&&i| slots[i].end > 0);
        for i in started_jobs.into_iter().chain(fresh) {
            if ready[i] > day {
                next_ready = next_ready.min(ready[i]);
                continue;
            }
            let useful = jobs[i].crew.min(left[i].ceil().max(1.0) as u32);
            let crew = useful.min(free);
            slots[i].short_of_workers |= crew < useful;
            if crew > 0 {
                free -= crew;
                run_days = run_days.min((left[i] / f64::from(crew)) as u32).max(1);
                crews.push((i, crew));
            }
        }
        if crews.is_empty() {
            day = next_ready;
            continue;
        }
        let started = day;
        let mut worked = 0;
        while worked < run_days && day < next_ready {
            worked += u32::from(works(day));
            day += 1;
        }
        for (i, crew) in crews {
            if slots[i].end == 0 {
                slots[i].start = started;
            }
            slots[i].end = day;
            left[i] -= f64::from(crew * worked);
            if left[i] <= 1e-9 {
                for &(j, wait) in &followers[i] {
                    blocked[j] -= 1;
                    ready[j] = ready[j].max(day + wait);
                }
                open.retain(|&j| j != i);
            }
        }
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(worker_days: f64, crew: u32, after: &[(usize, u32)]) -> Job {
        Job {
            worker_days,
            crew,
            after: after.to_vec(),
        }
    }

    fn days(jobs: &[Job], workers: u32) -> u32 {
        plan(jobs, workers, workers, 7).days[workers as usize - 1]
    }

    #[test]
    fn shares_the_work_up_to_the_crew_limit() {
        let jobs = [job(12.0, 4, &[])];
        assert_eq!(days(&jobs, 1), 12);
        assert_eq!(days(&jobs, 3), 4);
        assert_eq!(days(&jobs, 4), 3);
        assert_eq!(days(&jobs, 50), 3);
    }

    #[test]
    fn waiting_runs_through_days_off_but_work_does_not() {
        // Day 0 is a Monday. The first job ends on Friday evening.
        let jobs = [job(5.0, 1, &[]), job(1.0, 1, &[(0, 2)])];
        let five_day_week = plan(&jobs, 1, 1, 5).slots;
        assert_eq!((five_day_week[0].start, five_day_week[0].end), (0, 5));
        assert_eq!((five_day_week[1].start, five_day_week[1].end), (7, 8));
    }

    #[test]
    fn overlaps_work_that_does_not_depend_on_each_other() {
        let jobs = [job(4.0, 1, &[]), job(4.0, 1, &[]), job(1.0, 1, &[(0, 0)])];
        assert_eq!(days(&jobs, 1), 9);
        assert_eq!(days(&jobs, 2), 5);
    }

    #[test]
    fn gives_scarce_workers_to_the_longest_chain() {
        let jobs = [job(2.0, 1, &[]), job(2.0, 1, &[]), job(1.0, 1, &[(1, 10)])];
        let slots = plan(&jobs, 1, 1, 7).slots;
        assert_eq!(slots[1].start, 0);
        assert!(slots[0].short_of_workers && !slots[1].short_of_workers);
        assert_eq!(slots[2].end, 13);
    }

    #[test]
    fn the_schedule_matches_the_promised_days() {
        let jobs: Vec<Job> = (0..40)
            .map(|i: usize| {
                let after: Vec<(usize, u32)> = [i * 7 % 11, i * 5 % 13]
                    .iter()
                    .filter(|&&back| back > 0 && back <= i)
                    .map(|&back| (i - back, (i % 4) as u32))
                    .collect();
                job(1.3 + (i * 17 % 23) as f64, 1 + (i % 6) as u32, &after)
            })
            .collect();
        for workers in 1..=30 {
            let plan = plan(&jobs, workers, 30, 6);
            assert!(plan.days.is_sorted_by(|fewer, more| fewer >= more));
            let finish = plan.slots.iter().map(|slot| slot.end).max().unwrap();
            assert_eq!(finish, plan.days[workers as usize - 1]);
            for (job, slot) in jobs.iter().zip(&plan.slots) {
                for &(before, wait) in &job.after {
                    assert!(slot.start >= plan.slots[before].end + wait);
                }
            }
        }
    }
}
