//! Seed-independent multi-seed robust rotation planner maximizing dummy DPR over fixed cycles.

mod lns;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, num::NonZeroU32, thread};

use serde::Serialize;

use super::{
    MAX_ROLLOUT_STEPS,
    nrpa::{
        FastRng, NRPA_ITERATIONS, NRPA_LEVEL, PolicyMap, SAMPLE_TEMPS, TraceStep, adapt_policy,
        decayed_policy, pick_policy_action, sample_action, split_budget,
    },
    policy::{RolloutPolicy, planner_action_priority, policy_action_key, pruned_actions},
};
use crate::{
    Battle, BattleError, Command, DprResult, Outcome, PreparedBattle,
    battle::analysis::{AV_MICROS, collect_dpr_replay, offensive_priority},
};
use lns::{DprRepairCtx, evaluate_dpr_policy, evaluate_dpr_template, run_dpr_lns};

const ROBUST_DPR_SEEDS: [u32; 5] = [101, 202, 303, 404, 505];
const ROBUST_DPR_ROUNDS: usize = 2;
const POLISH_MIN_LEFTOVER: u32 = 8_000;

/// Aggregate multi-seed DPR rotation search outcome independent of `plan.seed`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RobustDprSearch {
    pub evaluated: u32,
    pub budget: u32,
    pub sample_count: u32,
    pub mean_total_damage: u64,
    pub mean_dpr: f64,
    pub min_total_damage: u64,
    pub max_total_damage: u64,
    pub representative_seed: u32,
    pub commands: Vec<Command>,
    pub result: DprResult,
}

/// Optional tuning controls for `plan_robust_dpr_rotation_with_options`.
pub struct DprSearchOptions<'a> {
    pub budget: NonZeroU32,
    pub max_threads: Option<usize>,
    pub seed_template: Option<&'a [Command]>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum DprBaseline {
    FixedDpr,
    PlannerMiddle,
    HoldUltUnbroken,
    BreakFocus,
}

const ALL_DPR_BASELINES: [DprBaseline; 4] = [
    DprBaseline::FixedDpr,
    DprBaseline::PlannerMiddle,
    DprBaseline::HoldUltUnbroken,
    DprBaseline::BreakFocus,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct DprScore {
    pub(super) completed: bool,
    pub(super) damage: u64,
}

impl DprScore {
    pub(super) const fn worst() -> Self {
        Self {
            completed: false,
            damage: 0,
        }
    }

    pub(super) const fn key(self) -> (bool, u64) {
        (self.completed, self.damage)
    }
}

pub(super) struct DprCandidate {
    pub(super) scores: Vec<DprScore>,
    pub(super) seed_commands: Vec<Vec<Command>>,
    pub(super) all_completed: bool,
    pub(super) mean_damage: u64,
    pub(super) min_damage: u64,
    pub(super) max_damage: u64,
    pub(super) rep_idx: usize,
}

impl DprCandidate {
    pub(super) fn from_results(scores: Vec<DprScore>, seed_commands: Vec<Vec<Command>>) -> Self {
        let all_completed = scores.iter().all(|s| s.completed);
        let mut ranked: Vec<(u64, usize)> = scores
            .iter()
            .enumerate()
            .map(|(i, s)| (s.damage, i))
            .collect();
        ranked.sort_unstable();
        let sum = ranked
            .iter()
            .fold(0_u64, |acc, &(dmg, _)| acc.saturating_add(dmg));
        let count = ranked.len().max(1) as u64;
        let mean_damage = sum / count;
        let min_damage = ranked.first().map_or(0, |&(d, _)| d);
        let max_damage = ranked.last().map_or(0, |&(d, _)| d);
        let rep_idx = ranked.get(ranked.len() / 2).map_or(0, |&(_, i)| i);
        Self {
            scores,
            seed_commands,
            all_completed,
            mean_damage,
            min_damage,
            max_damage,
            rep_idx,
        }
    }

    pub(super) const fn key(&self) -> (bool, u64, u64, u64) {
        (
            self.all_completed,
            self.mean_damage,
            self.min_damage,
            self.max_damage,
        )
    }
}

pub(super) struct DprState {
    pub(super) best: Option<DprCandidate>,
    pub(super) best_baseline: DprBaseline,
    pub(super) learned_policy: PolicyMap,
    pub(super) end_av: u64,
    pub(super) middle_id: String,
    pub(super) budget_rem: u32,
}

impl DprState {
    pub(super) fn consider(&mut self, candidate: DprCandidate, policy: Option<&PolicyMap>) -> bool {
        if !candidate.all_completed && self.best.as_ref().is_some_and(|b| b.all_completed) {
            return false;
        }
        let improved = self
            .best
            .as_ref()
            .is_none_or(|current| candidate.key() > current.key());
        if improved {
            if let Some(pol) = policy
                && !pol.is_empty()
            {
                self.learned_policy = pol.clone();
            }
            self.best = Some(candidate);
        } else if self.learned_policy.is_empty()
            && let Some(pol) = policy
            && !pol.is_empty()
        {
            self.learned_policy = pol.clone();
        }
        improved
    }
}

struct WorkerBest {
    score: DprScore,
    commands: Vec<Command>,
    policy: PolicyMap,
    evaluated: u32,
}

impl WorkerBest {
    fn worst() -> Self {
        Self {
            score: DprScore::worst(),
            commands: Vec::new(),
            policy: HashMap::new(),
            evaluated: 0,
        }
    }
}

struct NrpaPlay {
    score: DprScore,
    commands: Vec<Command>,
}

impl NrpaPlay {
    fn worst() -> Self {
        Self {
            score: DprScore::worst(),
            commands: Vec::new(),
        }
    }
}

struct DprWorkerSpec<'a> {
    start: &'a Battle<'a>,
    end_av: u64,
    round: usize,
    level: u8,
    iterations: usize,
    warm_policy: Option<&'a PolicyMap>,
}

struct DprSearchCtx<'a> {
    start: &'a Battle<'a>,
    end_av: u64,
    sample_temp: f64,
    iterations: usize,
    budget: u32,
    evaluated: u32,
    rng: FastRng,
    scratch: Vec<f64>,
    deltas: PolicyMap,
}

/// Plans a robust multi-seed rotation maximizing total dummy damage over `cycles`.
pub fn plan_robust_dpr_rotation(
    plan: &PreparedBattle,
    toughness: &[u16],
    cycles: NonZeroU32,
    budget: NonZeroU32,
) -> Result<RobustDprSearch, BattleError> {
    plan_robust_dpr_rotation_with_options(
        plan,
        toughness,
        cycles,
        DprSearchOptions {
            budget,
            max_threads: None,
            seed_template: None,
        },
    )
}

/// Plans a robust multi-seed DPR rotation with explicit thread cap and optional seed template.
pub fn plan_robust_dpr_rotation_with_options(
    plan: &PreparedBattle,
    toughness: &[u16],
    cycles: NonZeroU32,
    options: DprSearchOptions<'_>,
) -> Result<RobustDprSearch, BattleError> {
    let total_budget = options.budget.get();
    let dummy_plan = plan.with_dummies(toughness)?;
    let end_av = (150 + 100 * (u64::from(cycles.get()) - 1)) * AV_MICROS;
    let middle_id = dummy_plan.units[dummy_plan.ally_count + (toughness.len() - 1) / 2]
        .id
        .clone();

    let seeds = select_seeds(total_budget);
    let seed_plans: Vec<PreparedBattle> = seeds.iter().map(|&s| dummy_plan.with_seed(s)).collect();
    let starts: Vec<Battle<'_>> = seed_plans
        .iter()
        .map(|p| Battle::start_dummy_fast(p, end_av))
        .collect();

    let mut state = DprState {
        best: None,
        best_baseline: DprBaseline::FixedDpr,
        learned_policy: PolicyMap::new(),
        end_av,
        middle_id,
        budget_rem: total_budget,
    };

    run_baselines(&starts, options.seed_template, &mut state)?;

    let nrpa_budget = state.budget_rem.saturating_mul(72) / 100;
    let max_threads = resolve_max_threads(options.max_threads, starts.len());
    run_cross_seed_nrpa(
        &starts,
        nrpa_budget,
        ROBUST_DPR_ROUNDS,
        0,
        max_threads,
        &mut state,
    )?;

    run_dpr_lns(&starts, &mut state)?;

    if state.budget_rem >= POLISH_MIN_LEFTOVER {
        let polish_budget = state.budget_rem.saturating_mul(3) / 4;
        if run_cross_seed_nrpa(
            &starts,
            polish_budget,
            1,
            ROBUST_DPR_ROUNDS,
            max_threads,
            &mut state,
        )? && state.budget_rem > 0
        {
            run_dpr_lns(&starts, &mut state)?;
        }
    }

    build_dpr_result(plan, toughness, cycles, seeds, total_budget, state)
}

fn select_seeds(budget: u32) -> &'static [u32] {
    if budget >= 5_000 {
        &ROBUST_DPR_SEEDS
    } else if budget >= 1_000 {
        &ROBUST_DPR_SEEDS[..3]
    } else {
        &ROBUST_DPR_SEEDS[..1]
    }
}

fn resolve_max_threads(requested: Option<usize>, k: usize) -> usize {
    match requested {
        Some(limit) => limit.clamp(1, k.max(1)),
        None => thread::available_parallelism()
            .map(|n| n.get().clamp(1, k.max(1)))
            .unwrap_or(1),
    }
}

fn run_baselines(
    starts: &[Battle<'_>],
    seed_template: Option<&[Command]>,
    state: &mut DprState,
) -> Result<(), BattleError> {
    for baseline in ALL_DPR_BASELINES {
        if state.budget_rem == 0 {
            break;
        }
        let mut scores = Vec::with_capacity(starts.len());
        let mut cmds = Vec::with_capacity(starts.len());
        for start in starts {
            let (score, run_cmds) = rollout_baseline(
                start.clone(),
                baseline,
                &state.middle_id,
                state.end_av,
                &mut state.budget_rem,
            )?;
            scores.push(score);
            cmds.push(run_cmds);
        }
        if state.consider(DprCandidate::from_results(scores, cmds), None) {
            state.best_baseline = baseline;
        }
    }

    if let Some(template) = seed_template
        && !template.is_empty()
        && state.budget_rem > 0
    {
        let empty = PolicyMap::new();
        let ctx = DprRepairCtx {
            learned: &empty,
            fallback: state.best_baseline,
            middle_id: &state.middle_id,
            end_av: state.end_av,
        };
        let cand = eval_template_all_seeds(starts, template, &ctx, &mut state.budget_rem)?;
        state.consider(cand, None);
    }
    Ok(())
}

pub(super) fn pick_baseline_action(
    battle: &Battle<'_>,
    baseline: DprBaseline,
    middle_id: &str,
) -> Option<Command> {
    let actions = battle.legal_actions();
    match baseline {
        DprBaseline::FixedDpr => actions.into_iter().min_by_key(|c| {
            (
                offensive_priority(battle, c),
                c.target_id.as_deref() != Some(middle_id),
            )
        }),
        DprBaseline::PlannerMiddle => actions.into_iter().min_by_key(|c| {
            (
                planner_action_priority(battle, c),
                c.target_id.as_deref() != Some(middle_id),
            )
        }),
        DprBaseline::HoldUltUnbroken => actions
            .into_iter()
            .min_by_key(|c| policy_action_key(battle, c, RolloutPolicy::HoldUltUnbroken)),
        DprBaseline::BreakFocus => actions
            .into_iter()
            .min_by_key(|c| policy_action_key(battle, c, RolloutPolicy::BreakFocus)),
    }
}

fn rollout_baseline(
    mut battle: Battle<'_>,
    baseline: DprBaseline,
    middle_id: &str,
    end_av: u64,
    budget_rem: &mut u32,
) -> Result<(DprScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(64);
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= end_av {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let Some(cmd) = pick_baseline_action(&battle, baseline, middle_id) else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&cmd)?;
        commands.push(cmd);
    }
    let score = DprScore {
        completed: !budget_exhausted,
        damage: battle.dummy_damage_total(),
    };
    Ok((score, commands))
}

fn run_cross_seed_nrpa(
    starts: &[Battle<'_>],
    budget: u32,
    rounds: usize,
    round_offset: usize,
    max_threads: usize,
    state: &mut DprState,
) -> Result<bool, BattleError> {
    let k = starts.len();
    if budget == 0 || k == 0 {
        return Ok(false);
    }
    let level = if budget >= 2_500 { NRPA_LEVEL } else { 1 };
    let iterations = if budget >= 10_000 { NRPA_ITERATIONS } else { 8 };
    let mut any_improved = false;
    let mut remaining_pool = budget.min(state.budget_rem);

    for rel_round in 0..rounds {
        remaining_pool = remaining_pool.min(state.budget_rem);
        let round_idx = round_offset + rel_round;
        let round_budget = remaining_pool / u32::try_from(rounds - rel_round).unwrap_or(1);
        if round_budget == 0 {
            break;
        }
        let worker_budgets = split_budget(round_budget, k);
        let warm_ref = if round_idx > 0 && !state.learned_policy.is_empty() {
            Some(&state.learned_policy)
        } else {
            None
        };
        let results = run_round_workers(
            starts,
            &worker_budgets,
            round_idx,
            level,
            iterations,
            warm_ref,
            state.end_av,
            max_threads,
        )?;
        for best in results {
            let spent = best.evaluated.min(state.budget_rem);
            state.budget_rem = state.budget_rem.saturating_sub(spent);
            remaining_pool = remaining_pool.saturating_sub(spent);
            if best.score.completed && state.budget_rem > 0 && verify_worker(starts, &best, state)?
            {
                any_improved = true;
            }
        }
    }
    Ok(any_improved)
}

#[allow(clippy::too_many_arguments)]
fn run_round_workers(
    starts: &[Battle<'_>],
    worker_budgets: &[u32],
    round_idx: usize,
    level: u8,
    iterations: usize,
    warm_policy: Option<&PolicyMap>,
    end_av: u64,
    max_threads: usize,
) -> Result<Vec<WorkerBest>, BattleError> {
    let k = starts.len();
    let mut results = Vec::with_capacity(k);
    for batch_start in (0..k).step_by(max_threads) {
        let batch_end = (batch_start + max_threads).min(k);
        if batch_end - batch_start == 1 {
            let seed_idx = (batch_start + round_idx) % k;
            let spec = DprWorkerSpec {
                start: &starts[seed_idx],
                end_av,
                round: round_idx,
                level,
                iterations,
                warm_policy,
            };
            results.push(run_dpr_worker(
                &spec,
                batch_start,
                worker_budgets[batch_start],
            )?);
            continue;
        }
        let batch: Vec<Result<WorkerBest, BattleError>> = thread::scope(|scope| {
            let handles: Vec<_> = (batch_start..batch_end)
                .map(|worker_id| {
                    let seed_idx = (worker_id + round_idx) % k;
                    let budget = worker_budgets[worker_id];
                    let spec = DprWorkerSpec {
                        start: &starts[seed_idx],
                        end_av,
                        round: round_idx,
                        level,
                        iterations,
                        warm_policy,
                    };
                    scope.spawn(move || run_dpr_worker(&spec, worker_id, budget))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("DPR NRPA worker panicked"))
                .collect()
        });
        for res in batch {
            results.push(res?);
        }
    }
    Ok(results)
}

fn verify_worker(
    starts: &[Battle<'_>],
    best: &WorkerBest,
    state: &mut DprState,
) -> Result<bool, BattleError> {
    let middle_id = state.middle_id.clone();
    let ctx = DprRepairCtx {
        learned: &best.policy,
        fallback: state.best_baseline,
        middle_id: &middle_id,
        end_av: state.end_av,
    };
    let mut improved = false;
    let cand = eval_template_all_seeds(starts, &best.commands, &ctx, &mut state.budget_rem)?;
    if state.consider(cand, Some(&best.policy)) {
        improved = true;
    }
    if !best.policy.is_empty() && state.budget_rem > 0 {
        let mut scores = Vec::with_capacity(starts.len());
        let mut cmds = Vec::with_capacity(starts.len());
        for start in starts {
            let (score, run_cmds) =
                evaluate_dpr_policy(start.clone(), &ctx, &mut state.budget_rem)?;
            scores.push(score);
            cmds.push(run_cmds);
        }
        if state.consider(DprCandidate::from_results(scores, cmds), Some(&best.policy)) {
            improved = true;
        }
    }
    Ok(improved)
}

fn eval_template_all_seeds(
    starts: &[Battle<'_>],
    template: &[Command],
    ctx: &DprRepairCtx<'_>,
    budget_rem: &mut u32,
) -> Result<DprCandidate, BattleError> {
    let mut scores = Vec::with_capacity(starts.len());
    let mut cmds = Vec::with_capacity(starts.len());
    for start in starts {
        let (score, run_cmds) =
            evaluate_dpr_template(start.clone(), template, ctx, None, budget_rem)?;
        scores.push(score);
        cmds.push(run_cmds);
    }
    Ok(DprCandidate::from_results(scores, cmds))
}

fn run_dpr_worker(
    spec: &DprWorkerSpec<'_>,
    worker_id: usize,
    budget: u32,
) -> Result<WorkerBest, BattleError> {
    let seed = 0x9E37_79B9_7F4A_7C15_u64
        ^ ((spec.round as u64)
            .wrapping_add(1)
            .wrapping_mul(0x94D0_49BB_1331_11EB))
        ^ ((worker_id as u64)
            .wrapping_add(1)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let mut ctx = DprSearchCtx {
        start: spec.start,
        end_av: spec.end_av,
        sample_temp: SAMPLE_TEMPS[worker_id % SAMPLE_TEMPS.len()],
        iterations: spec.iterations,
        budget,
        evaluated: 0,
        rng: FastRng(seed),
        scratch: Vec::with_capacity(32),
        deltas: HashMap::with_capacity(128),
    };
    let mut best = WorkerBest::worst();
    let mut restart = 0_usize;
    while ctx.evaluated < ctx.budget {
        let policy = if restart == 0
            && worker_id.is_multiple_of(2)
            && let Some(shared) = spec.warm_policy
        {
            decayed_policy(shared)
        } else if restart > 0 && worker_id.is_multiple_of(2) && !best.policy.is_empty() {
            decayed_policy(&best.policy)
        } else {
            HashMap::with_capacity(256)
        };
        restart += 1;
        let before = ctx.evaluated;
        let (cand, _trace, final_policy) = nrpa_search(spec.level, policy, &mut ctx)?;
        if cand.score.key() > best.score.key() {
            best = WorkerBest {
                score: cand.score,
                commands: cand.commands,
                policy: final_policy,
                evaluated: 0,
            };
        } else if best.policy.is_empty() && !final_policy.is_empty() {
            best.policy = final_policy;
        }
        if ctx.evaluated == before {
            break;
        }
    }
    best.evaluated = ctx.evaluated;
    Ok(best)
}

fn nrpa_search(
    level: u8,
    mut policy: PolicyMap,
    ctx: &mut DprSearchCtx<'_>,
) -> Result<(NrpaPlay, Vec<TraceStep>, PolicyMap), BattleError> {
    if level == 0 {
        let (cand, trace) = playout(&policy, ctx)?;
        return Ok((cand, trace, HashMap::new()));
    }
    let mut best = NrpaPlay::worst();
    let mut best_trace = Vec::new();
    let mut best_policy = PolicyMap::new();
    for _ in 0..ctx.iterations {
        if ctx.evaluated >= ctx.budget {
            break;
        }
        let (cand, trace, _) = if level == 1 {
            let (c, tr) = playout(&policy, ctx)?;
            (c, tr, HashMap::new())
        } else {
            nrpa_search(level - 1, policy.clone(), ctx)?
        };
        let improved = cand.score.key() > best.score.key();
        if improved {
            best = cand;
            if best.score.completed && !trace.is_empty() {
                best_trace = trace;
            }
        }
        if best.score.completed && !best_trace.is_empty() {
            adapt_policy(&mut policy, &best_trace, &mut ctx.scratch, &mut ctx.deltas);
            if improved || best_policy.is_empty() {
                best_policy = policy.clone();
            }
        }
    }
    if best_policy.is_empty() {
        best_policy = policy;
    }
    let exported_trace = if best.score.completed {
        best_trace
    } else {
        Vec::new()
    };
    Ok((best, exported_trace, best_policy))
}

fn playout(
    policy: &PolicyMap,
    ctx: &mut DprSearchCtx<'_>,
) -> Result<(NrpaPlay, Vec<TraceStep>), BattleError> {
    let mut battle = ctx.start.clone();
    let mut commands = Vec::with_capacity(64);
    let mut trace = Vec::with_capacity(64);
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= ctx.end_av {
            break;
        }
        if ctx.evaluated >= ctx.budget {
            budget_exhausted = true;
            break;
        }
        let (actions, _) = pruned_actions(&battle);
        if actions.is_empty() {
            break;
        }
        let (chosen, step) = if actions.len() == 1 {
            (0, None)
        } else {
            let (idx, st) = sample_action(
                &battle,
                &actions,
                policy,
                ctx.sample_temp,
                &mut ctx.rng,
                &mut ctx.scratch,
            );
            (idx, Some(st))
        };
        let command = actions[chosen].clone();
        ctx.evaluated += 1;
        battle.apply(&command)?;
        commands.push(command);
        if let Some(st) = step {
            trace.push(st);
        }
    }
    let completed = !budget_exhausted;
    Ok((
        NrpaPlay {
            score: DprScore {
                completed,
                damage: battle.dummy_damage_total(),
            },
            commands,
        },
        if completed { trace } else { Vec::new() },
    ))
}

fn pick_repair_action(battle: &Battle<'_>, ctx: &DprRepairCtx<'_>) -> Option<Command> {
    if !ctx.learned.is_empty()
        && let Some(cmd) = pick_policy_action(battle, ctx.learned)
    {
        return Some(cmd);
    }
    pick_baseline_action(battle, ctx.fallback, ctx.middle_id)
}

fn build_dpr_result(
    plan: &PreparedBattle,
    toughness: &[u16],
    cycles: NonZeroU32,
    seeds: &[u32],
    total_budget: u32,
    state: DprState,
) -> Result<RobustDprSearch, BattleError> {
    let evaluated = total_budget.saturating_sub(state.budget_rem);
    let sample_count = seeds.len() as u32;
    let best = state.best.unwrap_or_else(|| {
        DprCandidate::from_results(
            vec![DprScore::worst(); seeds.len()],
            vec![Vec::new(); seeds.len()],
        )
    });
    let rep_seed = seeds[best.rep_idx];
    let commands = best.seed_commands[best.rep_idx].clone();
    let result = collect_dpr_replay(&plan.with_seed(rep_seed), toughness, cycles, &commands)?;
    let rounds = f64::from(cycles.get());
    Ok(RobustDprSearch {
        evaluated,
        budget: total_budget,
        sample_count,
        mean_total_damage: best.mean_damage,
        mean_dpr: best.mean_damage as f64 / rounds,
        min_total_damage: best.min_damage,
        max_total_damage: best.max_damage,
        representative_seed: rep_seed,
        commands,
        result,
    })
}
