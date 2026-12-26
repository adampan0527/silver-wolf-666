//! Cross-seed adaptive NRPA workers for multi-seed robust DPR maximization.

use std::{collections::HashMap, thread};

use super::{
    DprCandidate, DprScore, DprState, eval_template_all_seeds,
    lns::{DprRepairCtx, evaluate_dpr_policy},
};
use crate::{
    Battle, BattleError, Command, Outcome,
    battle::analysis::planner::{
        MAX_ROLLOUT_STEPS,
        nrpa::{
            FastRng, PolicyMap, SAMPLE_TEMPS, TraceStep, adapt_policy, decayed_policy,
            sample_action, split_budget,
        },
        policy::pruned_actions,
    },
};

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

pub(super) fn run_cross_seed_nrpa(
    starts: &[Battle<'_>],
    budget: u32,
    rounds: usize,
    round_offset: usize,
    avg_steps: u32,
    max_threads: usize,
    state: &mut DprState,
) -> Result<bool, BattleError> {
    let k = starts.len();
    if budget == 0 || k == 0 {
        return Ok(false);
    }
    let mut any_improved = false;
    let mut remaining_pool = budget.min(state.budget_rem);

    for rel_round in 0..rounds {
        remaining_pool = remaining_pool.min(state.budget_rem);
        let round_idx = round_offset + rel_round;
        let round_budget = remaining_pool / u32::try_from(rounds - rel_round).unwrap_or(1);
        if round_budget == 0 {
            break;
        }
        let (level, iterations) = choose_nrpa_shape(round_budget, k, avg_steps);
        let worker_budgets = split_budget(round_budget, k);
        let warm_ref = (!state.learned_policy.is_empty()).then_some(&state.learned_policy);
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
        let top_idx = results
            .iter()
            .enumerate()
            .filter(|(_, (_, b))| b.score.completed)
            .max_by_key(|(_, (_, b))| b.score.damage)
            .map(|(i, _)| i);
        for (idx, (seed_idx, best)) in results.into_iter().enumerate() {
            let spent = best.evaluated.min(state.budget_rem);
            state.budget_rem = state.budget_rem.saturating_sub(spent);
            remaining_pool = remaining_pool.saturating_sub(spent);
            if !best.score.completed || state.budget_rem == 0 {
                continue;
            }
            let beats_seed = state
                .best
                .as_ref()
                .is_none_or(|cur| best.score.damage > cur.scores[seed_idx].damage);
            if !beats_seed && Some(idx) != top_idx {
                continue;
            }
            let before_rem = state.budget_rem;
            if verify_worker(starts, &best, state)? {
                any_improved = true;
            }
            let verify_spent = before_rem.saturating_sub(state.budget_rem);
            remaining_pool = remaining_pool.saturating_sub(verify_spent);
        }
    }
    Ok(any_improved)
}

fn choose_nrpa_shape(round_budget: u32, k: usize, avg_steps: u32) -> (u8, usize) {
    let worker_budget = round_budget / u32::try_from(k.max(1)).unwrap_or(1);
    let rollouts = worker_budget / avg_steps.max(10);
    if rollouts >= 80 {
        (2, 8)
    } else if rollouts >= 40 {
        (2, 6)
    } else if rollouts >= 18 {
        (2, 4)
    } else {
        (1, usize::try_from(rollouts.clamp(4, 16)).unwrap_or(4))
    }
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
) -> Result<Vec<(usize, WorkerBest)>, BattleError> {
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
            let best = run_dpr_worker(&spec, batch_start, worker_budgets[batch_start])?;
            results.push((seed_idx, best));
            continue;
        }
        let batch: Vec<Result<(usize, WorkerBest), BattleError>> = thread::scope(|scope| {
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
                    scope.spawn(move || {
                        run_dpr_worker(&spec, worker_id, budget).map(|best| (seed_idx, best))
                    })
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
