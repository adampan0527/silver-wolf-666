//! Deterministic multi-round parallel NRPA with canonical-scale policy adaptation.

use std::{collections::HashMap, thread};

use super::{
    MAX_ROLLOUT_STEPS,
    eval::{
        EvalScore, has_major_vulnerability_debuff, primary_boss, primary_boss_phase,
        primary_boss_unbroken, team_low_hp,
    },
    policy::{planner_action_priority, pruned_actions},
};
use crate::{Action, Battle, BattleError, Command, Outcome};

const LOGICAL_WORKERS: usize = 4;
const ROUNDS: usize = 2;
pub(super) const NRPA_LEVEL: u8 = 2;
pub(super) const NRPA_ITERATIONS: usize = 10;
const NRPA_ALPHA: f64 = 0.75;
const WEIGHT_CLAMP: f64 = 5.0;
const WARM_DECAY: f64 = 0.4;
const SAMPLE_TEMPS: [f64; 5] = [0.65, 0.80, 0.95, 1.10, 1.25];

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub(super) struct ActionCode {
    wave_phase: u8,
    av_bucket: u16,
    sp_bucket: u8,
    ordinary_actor: u8,
    flags: u8,
    actor: u8,
    action: u8,
    target: u8,
}

pub(super) type PolicyMap = HashMap<ActionCode, f64>;

struct DecisionContext {
    wave_phase: u8,
    av_bucket: u16,
    sp_bucket: u8,
    ordinary_actor: u8,
    boss_broken: bool,
    team_low_hp: bool,
    global_window: bool,
    actor_window_mask: u8,
}

impl DecisionContext {
    fn from_battle(battle: &Battle<'_>) -> Self {
        let boss_broken = !primary_boss_unbroken(battle);
        let sp_cap = battle.skill_point_cap();
        let sp = battle.skill_points;
        let sp_bucket = if sp_cap <= 5 { sp.min(5) } else { sp.min(6) };
        let wave_phase =
            (battle.wave_index.min(63) * 4 + usize::from(primary_boss_phase(battle).min(3))) as u8;
        let av_bucket = (battle.av_micros / 15_000_000).min(u64::from(u16::MAX)) as u16;
        let ordinary_actor = battle.ordinary_actor.unwrap_or(255) as u8;
        let global_window = has_global_window(battle);
        let actor_window_mask = compute_actor_window_mask(battle);
        Self {
            wave_phase,
            av_bucket,
            sp_bucket,
            ordinary_actor,
            boss_broken,
            team_low_hp: team_low_hp(battle),
            global_window,
            actor_window_mask,
        }
    }

    fn encode(&self, battle: &Battle<'_>, cmd: &Command) -> ActionCode {
        let actor = battle
            .plan
            .units
            .iter()
            .position(|u| u.id == cmd.actor_id)
            .unwrap_or(255) as u8;
        let target = cmd
            .target_id
            .as_deref()
            .and_then(|id| battle.plan.units.iter().position(|u| u.id == id))
            .unwrap_or(255) as u8;
        let action = action_code(cmd.action);
        let window_active =
            self.global_window || (actor < 4 && (self.actor_window_mask & (1 << actor)) != 0);
        let flags = u8::from(self.boss_broken)
            | (u8::from(window_active) << 1)
            | (u8::from(self.team_low_hp) << 2);
        ActionCode {
            wave_phase: self.wave_phase,
            av_bucket: self.av_bucket,
            sp_bucket: self.sp_bucket,
            ordinary_actor: self.ordinary_actor,
            flags,
            actor,
            action,
            target,
        }
    }
}

fn has_global_window(battle: &Battle<'_>) -> bool {
    let support_window = battle.allies().any(|ally| {
        if !battle.is_targetable(ally) {
            return false;
        }
        let state = &battle.units[ally];
        state.robin_state.in_concerto() || state.ruan_mei_state.is_field_active(state.normal_turns)
    });
    support_window
        || primary_boss(battle).is_some_and(|boss| has_major_vulnerability_debuff(battle, boss))
}

fn compute_actor_window_mask(battle: &Battle<'_>) -> u8 {
    let mut mask = 0_u8;
    for ally in 0..battle.plan.ally_count.min(4) {
        let state = &battle.units[ally];
        let targeted_buff = battle.allies().any(|owner| {
            if !battle.is_targetable(owner) {
                return false;
            }
            let owner_state = &battle.units[owner];
            owner_state.sunday_state.is_beatified(ally)
                || owner_state
                    .sparkle_state
                    .has_active_ally_buff(ally, state.finished_turns)
        });
        let active = targeted_buff
            || battle.in_extra_turn(ally)
            || state.advanced_to_front
            || battle.has_temporary_external_ally_buff(ally)
            || battle.certified_banger(ally).is_some();
        if active {
            mask |= 1 << ally;
        }
    }
    mask
}

struct TraceStep {
    codes: Vec<ActionCode>,
    priors: Vec<f64>,
    chosen: usize,
}

pub(super) struct NrpaBest {
    pub score: EvalScore,
    pub commands: Vec<Command>,
    pub policy: PolicyMap,
    pub evaluated: u32,
}

impl NrpaBest {
    fn worst() -> Self {
        Self {
            score: EvalScore::worst(),
            commands: Vec::new(),
            policy: HashMap::new(),
            evaluated: 0,
        }
    }
}

struct NrpaCandidate {
    score: EvalScore,
    commands: Vec<Command>,
}

impl NrpaCandidate {
    fn worst() -> Self {
        Self {
            score: EvalScore::worst(),
            commands: Vec::new(),
        }
    }
}

struct FastRng(u64);

impl FastRng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_f64(&mut self) -> f64 {
        const SCALE: f64 = 1.0 / ((1_u64 << 53) as f64);
        ((self.next_u64() >> 11) as f64) * SCALE
    }
}

pub(super) struct RoundSpec<'a> {
    pub(super) start: &'a Battle<'a>,
    pub(super) round: usize,
    pub(super) level: u8,
    pub(super) iterations: usize,
    pub(super) shared_best_av: u64,
    pub(super) total_encounter_hp: u64,
    pub(super) warm_policy: Option<&'a PolicyMap>,
}

struct SearchCtx<'a> {
    start: &'a Battle<'a>,
    total_encounter_hp: u64,
    sample_temp: f64,
    iterations: usize,
    budget: u32,
    evaluated: u32,
    rng: FastRng,
    local_best_av: u64,
    scratch: Vec<f64>,
    deltas: PolicyMap,
}

/// Runs deterministic multi-round parallel NRPA with synchronized AV bounds between rounds.
/// `available_parallelism` controls only the thread batch size and never alters logical tasks.
pub(super) fn run_parallel_nrpa(
    start: &Battle<'_>,
    total_budget: u32,
    initial_best_av: u64,
    total_encounter_hp: u64,
) -> Result<NrpaBest, BattleError> {
    if total_budget == 0 {
        return Ok(NrpaBest::worst());
    }
    let (rounds, logical_workers, level, iterations) = if total_budget >= 8_000 {
        (ROUNDS, LOGICAL_WORKERS, NRPA_LEVEL, NRPA_ITERATIONS)
    } else if total_budget >= 2_000 {
        (1, 1, NRPA_LEVEL, 8)
    } else {
        (1, 1, 1, 8)
    };
    let max_threads = thread::available_parallelism()
        .map(|n| n.get().clamp(1, logical_workers))
        .unwrap_or(1);

    let mut overall = NrpaBest::worst();
    let mut shared_best_av = initial_best_av;
    let mut global_best_policy = PolicyMap::new();
    let mut total_eval = 0_u32;

    for round in 0..rounds {
        let round_budget =
            total_budget.saturating_sub(total_eval) / u32::try_from(rounds - round).unwrap_or(1);
        if round_budget == 0 {
            break;
        }
        let worker_budgets = split_budget(round_budget, logical_workers);
        let warm_ref = if round > 0 && !global_best_policy.is_empty() {
            Some(&global_best_policy)
        } else {
            None
        };
        let spec = RoundSpec {
            start,
            round,
            level,
            iterations,
            shared_best_av,
            total_encounter_hp,
            warm_policy: warm_ref,
        };
        let worker_results = run_round(&spec, &worker_budgets, max_threads)?;
        for best in worker_results {
            total_eval = total_eval.saturating_add(best.evaluated);
            if best.score.rank == 0 && best.score.victory_av < shared_best_av {
                shared_best_av = best.score.victory_av;
            }
            let better = best.score.key() < overall.score.key();
            if better {
                if !best.policy.is_empty() {
                    global_best_policy = best.policy.clone();
                }
                overall = best;
            } else if global_best_policy.is_empty() && !best.policy.is_empty() {
                global_best_policy = best.policy;
            }
        }
    }

    overall.policy = global_best_policy;
    overall.evaluated = total_eval.min(total_budget);
    Ok(overall)
}

/// Runs one deterministic warm-started parallel polish round reusing leftover LNS budget.
pub(super) fn run_polish_nrpa(
    start: &Battle<'_>,
    budget: u32,
    current_best_av: u64,
    total_encounter_hp: u64,
    warm_policy: &PolicyMap,
) -> Result<NrpaBest, BattleError> {
    if budget == 0 {
        return Ok(NrpaBest::worst());
    }
    let max_threads = thread::available_parallelism()
        .map(|n| n.get().clamp(1, LOGICAL_WORKERS))
        .unwrap_or(1);
    let worker_budgets = split_budget(budget, LOGICAL_WORKERS);
    let spec = RoundSpec {
        start,
        round: ROUNDS,
        level: NRPA_LEVEL,
        iterations: NRPA_ITERATIONS,
        shared_best_av: current_best_av,
        total_encounter_hp,
        warm_policy: (!warm_policy.is_empty()).then_some(warm_policy),
    };
    let mut overall = NrpaBest::worst();
    let mut total_eval = 0_u32;
    for best in run_round(&spec, &worker_budgets, max_threads)? {
        total_eval = total_eval.saturating_add(best.evaluated);
        if best.score.key() < overall.score.key() {
            overall = best;
        }
    }
    overall.evaluated = total_eval.min(budget);
    Ok(overall)
}

fn run_round(
    spec: &RoundSpec<'_>,
    worker_budgets: &[u32],
    max_threads: usize,
) -> Result<Vec<NrpaBest>, BattleError> {
    let mut results = Vec::with_capacity(worker_budgets.len());
    for batch_start in (0..worker_budgets.len()).step_by(max_threads) {
        let batch_end = (batch_start + max_threads).min(worker_budgets.len());
        if batch_end - batch_start == 1 {
            results.push(run_worker(spec, batch_start, worker_budgets[batch_start])?);
            continue;
        }
        let batch: Vec<Result<NrpaBest, BattleError>> = thread::scope(|scope| {
            let handles: Vec<_> = (batch_start..batch_end)
                .map(|worker_id| {
                    let budget = worker_budgets[worker_id];
                    scope.spawn(move || run_worker(spec, worker_id, budget))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("NRPA worker panicked"))
                .collect()
        });
        for res in batch {
            results.push(res?);
        }
    }
    Ok(results)
}

pub(super) fn split_budget(total: u32, workers: usize) -> Vec<u32> {
    let count = u32::try_from(workers).unwrap_or(1).max(1);
    let base = total / count;
    let rem = total % count;
    (0..count).map(|i| base + u32::from(i < rem)).collect()
}

/// Picks the highest-scoring legal action under a learned canonical-scale NRPA policy.
pub(super) fn pick_policy_action(battle: &Battle<'_>, policy: &PolicyMap) -> Option<Command> {
    let (actions, _) = pruned_actions(battle);
    if actions.is_empty() {
        return None;
    }
    let ctx = DecisionContext::from_battle(battle);
    actions.into_iter().max_by(|a, b| {
        let sa =
            prior_weight(battle, a) + policy.get(&ctx.encode(battle, a)).copied().unwrap_or(0.0);
        let sb =
            prior_weight(battle, b) + policy.get(&ctx.encode(battle, b)).copied().unwrap_or(0.0);
        sa.total_cmp(&sb)
    })
}

pub(super) fn run_worker(
    spec: &RoundSpec<'_>,
    worker_id: usize,
    budget: u32,
) -> Result<NrpaBest, BattleError> {
    let seed = 0x9E37_79B9_7F4A_7C15_u64
        ^ ((spec.round as u64)
            .wrapping_add(1)
            .wrapping_mul(0x94D0_49BB_1331_11EB))
        ^ ((worker_id as u64)
            .wrapping_add(1)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9));
    let mut ctx = SearchCtx {
        start: spec.start,
        total_encounter_hp: spec.total_encounter_hp,
        sample_temp: SAMPLE_TEMPS[worker_id % SAMPLE_TEMPS.len()],
        iterations: spec.iterations,
        budget,
        evaluated: 0,
        rng: FastRng(seed),
        local_best_av: spec.shared_best_av,
        scratch: Vec::with_capacity(32),
        deltas: HashMap::with_capacity(128),
    };
    let mut best = NrpaBest::worst();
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
        let before_eval = ctx.evaluated;
        let (candidate, _trace, final_policy) = nrpa_search(spec.level, policy, &mut ctx)?;
        if candidate.score.key() < best.score.key() {
            best = NrpaBest {
                score: candidate.score,
                commands: candidate.commands,
                policy: final_policy,
                evaluated: 0,
            };
        } else if best.policy.is_empty() && !final_policy.is_empty() {
            best.policy = final_policy;
        }
        if ctx.evaluated == before_eval {
            break;
        }
    }
    best.evaluated = ctx.evaluated;
    Ok(best)
}

fn decayed_policy(source: &PolicyMap) -> PolicyMap {
    source
        .iter()
        .map(|(&code, &weight)| (code, weight * WARM_DECAY))
        .collect()
}

fn nrpa_search(
    level: u8,
    mut policy: PolicyMap,
    ctx: &mut SearchCtx<'_>,
) -> Result<(NrpaCandidate, Vec<TraceStep>, PolicyMap), BattleError> {
    if level == 0 {
        let (candidate, trace) = playout(&policy, ctx)?;
        return Ok((candidate, trace, HashMap::new()));
    }

    let mut best = NrpaCandidate::worst();
    let mut best_trace = Vec::new();
    let mut best_policy = PolicyMap::new();

    for _ in 0..ctx.iterations {
        if ctx.evaluated >= ctx.budget {
            break;
        }
        let (candidate, trace, _child_policy) = if level == 1 {
            let (cand, tr) = playout(&policy, ctx)?;
            (cand, tr, HashMap::new())
        } else {
            nrpa_search(level - 1, policy.clone(), ctx)?
        };
        let improved = candidate.score.key() < best.score.key()
            || (best.score.rank >= 2 && candidate.score.is_complete());
        if improved {
            best = candidate;
            if best.score.is_complete() && !trace.is_empty() {
                best_trace = trace;
            }
        }
        if best.score.is_complete() && !best_trace.is_empty() {
            adapt_policy(&mut policy, &best_trace, &mut ctx.scratch, &mut ctx.deltas);
            if improved || best_policy.is_empty() {
                best_policy = policy.clone();
            }
        }
    }

    if best_policy.is_empty() {
        best_policy = policy;
    }
    let exported_trace = if best.score.is_complete() {
        best_trace
    } else {
        Vec::new()
    };
    Ok((best, exported_trace, best_policy))
}

fn playout(
    policy: &PolicyMap,
    ctx: &mut SearchCtx<'_>,
) -> Result<(NrpaCandidate, Vec<TraceStep>), BattleError> {
    let mut battle = ctx.start.clone();
    let mut commands = Vec::with_capacity(64);
    let mut trace = Vec::with_capacity(64);
    let mut budget_exhausted = false;

    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= ctx.local_best_av {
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
            let (idx, step) = sample_action(&battle, &actions, policy, ctx);
            (idx, Some(step))
        };
        let command = actions[chosen].clone();
        ctx.evaluated += 1;
        battle.apply(&command)?;
        commands.push(command);
        if let Some(step) = step {
            trace.push(step);
        }
    }

    if battle.outcome == Outcome::Victory {
        let av = battle.av_micros;
        if av < ctx.local_best_av {
            ctx.local_best_av = av;
        }
        return Ok((
            NrpaCandidate {
                score: EvalScore::victory(av),
                commands,
            },
            trace,
        ));
    }

    if budget_exhausted {
        return Ok((
            NrpaCandidate {
                score: EvalScore::aborted_from(&battle),
                commands,
            },
            Vec::new(),
        ));
    }

    Ok((
        NrpaCandidate {
            score: EvalScore::completed_non_victory(&battle, ctx.total_encounter_hp),
            commands,
        },
        trace,
    ))
}

fn sample_action(
    battle: &Battle<'_>,
    actions: &[Command],
    policy: &PolicyMap,
    ctx: &mut SearchCtx<'_>,
) -> (usize, TraceStep) {
    let decision = DecisionContext::from_battle(battle);
    let mut codes = Vec::with_capacity(actions.len());
    let mut priors = Vec::with_capacity(actions.len());
    ctx.scratch.clear();
    let mut max_logit = f64::NEG_INFINITY;

    for cmd in actions {
        let code = decision.encode(battle, cmd);
        let prior = prior_weight(battle, cmd);
        let logit = (prior + policy.get(&code).copied().unwrap_or(0.0)) / ctx.sample_temp;
        max_logit = max_logit.max(logit);
        codes.push(code);
        priors.push(prior);
        ctx.scratch.push(logit);
    }

    let mut sum = 0.0;
    for logit in &mut ctx.scratch {
        let e = (*logit - max_logit).exp();
        *logit = e;
        sum += e;
    }

    let threshold = ctx.rng.next_f64() * sum;
    let mut acc = 0.0;
    let mut chosen = actions.len() - 1;
    for (idx, &w) in ctx.scratch.iter().enumerate() {
        acc += w;
        if acc >= threshold {
            chosen = idx;
            break;
        }
    }

    (
        chosen,
        TraceStep {
            codes,
            priors,
            chosen,
        },
    )
}

/// Applies canonical-scale (temp = 1.0) snapshot gradient updates with weight clamping.
fn adapt_policy(
    policy: &mut PolicyMap,
    trace: &[TraceStep],
    logits: &mut Vec<f64>,
    deltas: &mut PolicyMap,
) {
    deltas.clear();
    for step in trace {
        logits.clear();
        let mut max_logit = f64::NEG_INFINITY;
        for (&code, &prior) in step.codes.iter().zip(&step.priors) {
            let logit = prior + policy.get(&code).copied().unwrap_or(0.0);
            max_logit = max_logit.max(logit);
            logits.push(logit);
        }
        let mut sum = 0.0;
        for logit in logits.iter_mut() {
            let e = (*logit - max_logit).exp();
            *logit = e;
            sum += e;
        }
        if sum <= 0.0 || !sum.is_finite() {
            continue;
        }
        *deltas.entry(step.codes[step.chosen]).or_insert(0.0) += NRPA_ALPHA;
        for (idx, &code) in step.codes.iter().enumerate() {
            *deltas.entry(code).or_insert(0.0) -= NRPA_ALPHA * (logits[idx] / sum);
        }
    }
    for (code, delta) in deltas.drain() {
        let entry = policy.entry(code).or_insert(0.0);
        *entry = (*entry + delta).clamp(-WEIGHT_CLAMP, WEIGHT_CLAMP);
    }
}

fn action_code(action: Action) -> u8 {
    match action {
        Action::Basic => 0,
        Action::Skill => 1,
        Action::EnhancedSkill => 2,
        Action::Ultimate => 3,
        Action::EnhancedUltimate => 4,
        Action::AssistSkill => 5,
        Action::ElationSkill => 6,
    }
}

fn prior_weight(battle: &Battle<'_>, cmd: &Command) -> f64 {
    match planner_action_priority(battle, cmd) {
        0 => 0.8,
        1 => 0.55,
        2 => 0.35,
        3 => 0.15,
        _ => 0.0,
    }
}

#[cfg(test)]
pub(super) fn test_adapt_snapshot_and_export(
    policy: &mut PolicyMap,
    codes: Vec<ActionCode>,
    priors: Vec<f64>,
    chosen: usize,
) {
    let trace = vec![
        TraceStep {
            codes: codes.clone(),
            priors: priors.clone(),
            chosen,
        },
        TraceStep {
            codes,
            priors,
            chosen,
        },
    ];
    let mut scratch = Vec::new();
    let mut deltas = HashMap::new();
    adapt_policy(policy, &trace, &mut scratch, &mut deltas);
}

#[cfg(test)]
pub(super) fn test_action_code(action: u8, actor: u8, target: u8) -> ActionCode {
    ActionCode {
        wave_phase: 1,
        av_bucket: 0,
        sp_bucket: 3,
        ordinary_actor: actor,
        flags: 0,
        actor,
        action,
        target,
    }
}
