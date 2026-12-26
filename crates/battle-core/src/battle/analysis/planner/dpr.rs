//! Seed-independent multi-seed robust rotation planner maximizing dummy DPR over fixed cycles.

mod lns;
mod nrpa;
#[cfg(test)]
mod tests;

use std::{num::NonZeroU32, thread};

use serde::Serialize;

use super::{
    MAX_ROLLOUT_STEPS,
    nrpa::{PolicyMap, pick_policy_action},
    policy::{RolloutPolicy, planner_action_priority, policy_action_key},
};
use crate::{
    Battle, BattleError, Command, DprResult, Outcome, PreparedBattle,
    battle::analysis::{AV_MICROS, collect_dpr_replay, offensive_priority},
};
use lns::{DprRepairCtx, evaluate_dpr_policy, evaluate_dpr_template, run_dpr_lns};
use nrpa::run_cross_seed_nrpa;

const ROBUST_DPR_SEEDS: [u32; 5] = [101, 202, 303, 404, 505];
const ROBUST_DPR_ROUNDS: usize = 2;
const POLISH_MIN_LEFTOVER: u32 = 8_000;

/// Opaque learned state-keyed DPR policy transferable across speed/energy-shifted upgrades.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DprPolicy(pub(super) PolicyMap);

impl DprPolicy {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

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
    #[serde(skip)]
    pub learned_policy: DprPolicy,
}

/// Optional tuning controls for `plan_robust_dpr_rotation_with_options`.
pub struct DprSearchOptions<'a> {
    pub budget: NonZeroU32,
    pub max_threads: Option<usize>,
    pub seed_template: Option<&'a [Command]>,
    pub seed_policy: Option<&'a DprPolicy>,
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
            seed_policy: None,
        },
    )
}

/// Plans a robust multi-seed DPR rotation with explicit thread cap and optional seed hints.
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
        learned_policy: options.seed_policy.map(|p| p.0.clone()).unwrap_or_default(),
        end_av,
        middle_id,
        budget_rem: total_budget,
    };

    let avg_steps = run_baselines(
        &starts,
        options.seed_template,
        options.seed_policy,
        &mut state,
    )?;

    let nrpa_budget = state.budget_rem.saturating_mul(58) / 100;
    let max_threads = resolve_max_threads(options.max_threads, starts.len());
    run_cross_seed_nrpa(
        &starts,
        nrpa_budget,
        ROBUST_DPR_ROUNDS,
        0,
        avg_steps,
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
            avg_steps,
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
    seed_policy: Option<&DprPolicy>,
    state: &mut DprState,
) -> Result<u32, BattleError> {
    let mut step_sum = 0_u64;
    let mut step_runs = 0_u64;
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
            if score.completed {
                step_sum += run_cmds.len() as u64;
                step_runs += 1;
            }
            scores.push(score);
            cmds.push(run_cmds);
        }
        if state.consider(DprCandidate::from_results(scores, cmds), None) {
            state.best_baseline = baseline;
        }
    }

    let middle_id = state.middle_id.clone();
    if let Some(pol) = seed_policy
        && !pol.is_empty()
        && state.budget_rem > 0
    {
        let ctx = DprRepairCtx {
            learned: &pol.0,
            fallback: state.best_baseline,
            middle_id: &middle_id,
            end_av: state.end_av,
        };
        let mut scores = Vec::with_capacity(starts.len());
        let mut cmds = Vec::with_capacity(starts.len());
        for start in starts {
            let (score, run_cmds) =
                evaluate_dpr_policy(start.clone(), &ctx, &mut state.budget_rem)?;
            scores.push(score);
            cmds.push(run_cmds);
        }
        state.consider(DprCandidate::from_results(scores, cmds), Some(&pol.0));
    }

    if let Some(template) = seed_template
        && !template.is_empty()
        && state.budget_rem > 0
    {
        let empty = PolicyMap::new();
        let learned = seed_policy.map_or(&empty, |p| &p.0);
        let ctx = DprRepairCtx {
            learned,
            fallback: state.best_baseline,
            middle_id: &middle_id,
            end_av: state.end_av,
        };
        let cand = eval_template_all_seeds(starts, template, &ctx, &mut state.budget_rem)?;
        state.consider(cand, (!learned.is_empty()).then_some(learned));
    }

    let avg_steps = step_sum
        .checked_div(step_runs)
        .map_or(40, |v| v.clamp(10, 200) as u32);
    Ok(avg_steps)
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
    let learned_policy = DprPolicy(state.learned_policy);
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
        learned_policy,
    })
}
