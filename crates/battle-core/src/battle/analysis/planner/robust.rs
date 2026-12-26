//! Seed-independent multi-seed robust rotation planner optimizing average AV across a fixed RNG suite.

pub(super) mod lns;

use std::{cmp::Reverse, num::NonZeroU32, thread};

use serde::Serialize;

use super::{
    MAX_ROLLOUT_STEPS,
    eval::{EvalScore, total_encounter_hp},
    lns::{RepairCtx, evaluate_policy_on_battle, evaluate_template_on_battle},
    nrpa::{
        NRPA_ITERATIONS, NRPA_LEVEL, NrpaBest, PolicyMap, RoundSpec, pick_policy_action,
        run_worker, split_budget,
    },
    policy::{ALL_POLICIES, RolloutPolicy, policy_action_key, pruned_actions},
};
use crate::{Battle, BattleError, Command, LogMode, Outcome, PreparedBattle, VictorySolution};

const ROBUST_SEEDS: [u32; 5] = [101, 202, 303, 404, 505];
const ROBUST_ROUNDS: usize = 2;
pub(super) const POLISH_MIN_LEFTOVER: u32 = 16_000;

/// Aggregate multi-seed planning outcome independent of the caller's input seed.
#[derive(Serialize)]
pub struct RobustVictorySearch {
    pub exact: bool,
    pub evaluated: u32,
    pub budget: u32,
    pub sample_count: u32,
    pub win_count: u32,
    pub mean_av_micros: Option<u64>,
    pub min_av_micros: Option<u64>,
    pub max_av_micros: Option<u64>,
    pub representative_seed: u32,
    pub victory: Option<VictorySolution>,
}

pub(super) struct RobustCandidate {
    pub(super) scores: Vec<EvalScore>,
    pub(super) seed_commands: Vec<Vec<Command>>,
    pub(super) win_count: u32,
    pub(super) mean_av_micros: u64,
    pub(super) min_av_micros: u64,
    pub(super) max_av_micros: u64,
    pub(super) av_sum: u64,
    pub(super) mean_adjusted_hp: u64,
    pub(super) rep_idx: usize,
}

impl RobustCandidate {
    pub(super) fn from_results(scores: Vec<EvalScore>, seed_commands: Vec<Vec<Command>>) -> Self {
        let count = scores.len().max(1) as u64;
        let mut winning: Vec<(u64, usize)> = scores
            .iter()
            .enumerate()
            .filter(|(_, s)| s.rank == 0)
            .map(|(i, s)| (s.victory_av, i))
            .collect();
        winning.sort_unstable();

        let win_count = winning.len() as u32;
        let (av_sum, mean_av_micros, min_av_micros, max_av_micros, rep_idx) = if winning.is_empty()
        {
            (u64::MAX, u64::MAX, u64::MAX, u64::MAX, 0)
        } else {
            let sum = winning
                .iter()
                .fold(0_u64, |acc, &(av, _)| acc.saturating_add(av));
            let mean = sum / winning.len() as u64;
            let min_av = winning[0].0;
            let max_av = winning[winning.len() - 1].0;
            let rep = winning[winning.len() / 2].1;
            (sum, mean, min_av, max_av, rep)
        };
        let hp_sum = scores
            .iter()
            .fold(0_u64, |acc, s| acc.saturating_add(s.adjusted_hp));
        Self {
            scores,
            seed_commands,
            win_count,
            mean_av_micros,
            min_av_micros,
            max_av_micros,
            av_sum,
            mean_adjusted_hp: hp_sum / count,
            rep_idx,
        }
    }

    pub(super) fn key(&self) -> (Reverse<u32>, u64, u64, u64) {
        (
            Reverse(self.win_count),
            self.mean_av_micros,
            self.max_av_micros,
            self.mean_adjusted_hp,
        )
    }

    pub(super) fn median_av(&self) -> u64 {
        self.scores[self.rep_idx].victory_av
    }

    pub(super) fn median_key(&self) -> (Reverse<u32>, u64, u64, u64) {
        (
            Reverse(self.win_count),
            self.median_av(),
            self.min_av_micros,
            self.mean_av_micros,
        )
    }

    pub(super) fn is_complete(&self) -> bool {
        self.scores.iter().all(|s| s.is_complete())
    }
}

pub(super) struct RobustState {
    pub(super) best: Option<RobustCandidate>,
    pub(super) best_policy: RolloutPolicy,
    pub(super) learned_policy: PolicyMap,
    pub(super) fast_elite: Option<(RobustCandidate, PolicyMap)>,
    pub(super) total_hp: u64,
    pub(super) budget_rem: u32,
}

impl RobustState {
    pub(super) fn worker_av_bound(&self, seed_idx: usize, k: usize) -> u64 {
        let Some(best) = self.best.as_ref().filter(|b| b.win_count == k as u32) else {
            return u64::MAX;
        };
        best.scores[seed_idx].victory_av.max(best.mean_av_micros)
    }

    pub(super) fn consider(
        &mut self,
        candidate: RobustCandidate,
        policy: Option<&PolicyMap>,
    ) -> bool {
        if !candidate.is_complete() && self.best.as_ref().is_some_and(RobustCandidate::is_complete)
        {
            return false;
        }
        let improved = self
            .best
            .as_ref()
            .is_none_or(|current| candidate.key() < current.key());
        if improved {
            if let Some(pol) = policy
                && !pol.is_empty()
            {
                self.learned_policy = pol.clone();
            }
            let new_mean = candidate.mean_av_micros;
            let new_wins = candidate.win_count;
            self.best = Some(candidate);
            if self
                .fast_elite
                .as_ref()
                .is_some_and(|(e, _)| e.win_count < new_wins || e.median_av() >= new_mean)
            {
                self.fast_elite = None;
            }
        } else {
            if self.best.as_ref().is_none_or(|b| b.win_count == 0)
                && self.learned_policy.is_empty()
                && let Some(pol) = policy
                && !pol.is_empty()
            {
                self.learned_policy = pol.clone();
            }
            let qualifies_elite = candidate.win_count > 0
                && self.best.as_ref().is_some_and(|b| {
                    candidate.win_count >= b.win_count && candidate.median_av() < b.mean_av_micros
                });
            if qualifies_elite
                && self
                    .fast_elite
                    .as_ref()
                    .is_none_or(|(e, _)| candidate.median_key() < e.median_key())
            {
                self.fast_elite = Some((candidate, policy.cloned().unwrap_or_default()));
            }
        }
        improved
    }
}

struct CrossRoundCfg<'a> {
    round_idx: usize,
    level: u8,
    iterations: usize,
    warm_policy: Option<&'a PolicyMap>,
    max_threads: usize,
}

/// Plans a rotation optimizing average AV and win rate across a fixed canonical seed ensemble.
/// The result is completely independent of `plan.seed` and deterministic across machines.
pub fn plan_robust_rotation(
    plan: &PreparedBattle,
    budget: NonZeroU32,
) -> Result<RobustVictorySearch, BattleError> {
    let total_budget = budget.get();
    let seeds = select_seeds(total_budget);
    let seed_plans: Vec<PreparedBattle> = seeds.iter().map(|&s| plan.with_seed(s)).collect();
    let starts: Vec<Battle<'_>> = seed_plans
        .iter()
        .map(|p| Battle::start(p, LogMode::Off))
        .collect();

    if starts[0].outcome != Outcome::Ongoing {
        return Ok(trivial_result(seeds, total_budget, &starts[0]));
    }

    let mut state = RobustState {
        best: None,
        best_policy: RolloutPolicy::GreedyLowHp,
        learned_policy: PolicyMap::new(),
        fast_elite: None,
        total_hp: total_encounter_hp(&starts[0]),
        budget_rem: total_budget,
    };

    run_baselines(&starts, &mut state)?;

    let has_win = state.best.as_ref().is_some_and(|b| b.win_count > 0);
    let nrpa_share = if has_win { 72 } else { 85 };
    let nrpa_budget = state.budget_rem.saturating_mul(nrpa_share) / 100;
    run_cross_seed_nrpa(&starts, nrpa_budget, ROBUST_ROUNDS, 0, &mut state)?;

    if state.best.as_ref().is_none_or(|b| b.win_count == 0) && state.budget_rem > 0 {
        run_pilot_fallback(&starts, &mut state)?;
    }

    lns::run_robust_lns(&starts, &mut state)?;

    if state.best.as_ref().is_some_and(|b| b.win_count > 0)
        && state.budget_rem >= POLISH_MIN_LEFTOVER
    {
        let polish_budget = state.budget_rem.saturating_mul(3) / 4;
        if run_cross_seed_nrpa(&starts, polish_budget, 1, ROBUST_ROUNDS, &mut state)?
            && state.budget_rem > 0
        {
            lns::run_robust_lns(&starts, &mut state)?;
        }
    }

    Ok(build_result(seeds, total_budget, state))
}

fn trivial_result(seeds: &[u32], total_budget: u32, start: &Battle<'_>) -> RobustVictorySearch {
    let won = start.outcome == Outcome::Victory;
    let av = won.then_some(start.av_micros);
    RobustVictorySearch {
        exact: true,
        evaluated: 0,
        budget: total_budget,
        sample_count: seeds.len() as u32,
        win_count: if won { seeds.len() as u32 } else { 0 },
        mean_av_micros: av,
        min_av_micros: av,
        max_av_micros: av,
        representative_seed: seeds[0],
        victory: av.map(|av_micros| VictorySolution {
            av_micros,
            commands: Vec::new(),
        }),
    }
}

fn select_seeds(budget: u32) -> &'static [u32] {
    if budget >= 5_000 {
        &ROBUST_SEEDS
    } else if budget >= 1_000 {
        &ROBUST_SEEDS[..3]
    } else {
        &ROBUST_SEEDS[..1]
    }
}

fn run_baselines(starts: &[Battle<'_>], state: &mut RobustState) -> Result<(), BattleError> {
    for policy in ALL_POLICIES {
        if state.budget_rem == 0 {
            break;
        }
        let mut scores = Vec::with_capacity(starts.len());
        let mut commands = Vec::with_capacity(starts.len());
        for start in starts {
            let (score, cmds) =
                run_policy_on_battle(start.clone(), policy, state.total_hp, &mut state.budget_rem)?;
            scores.push(score);
            commands.push(cmds);
        }
        let candidate = RobustCandidate::from_results(scores, commands);
        if state.consider(candidate, None) {
            state.best_policy = policy;
        }
    }
    Ok(())
}

fn run_policy_on_battle(
    mut battle: Battle<'_>,
    policy: RolloutPolicy,
    total_hp: u64,
    budget_rem: &mut u32,
) -> Result<(EvalScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(64);
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let Some(cmd) = battle
            .legal_actions()
            .into_iter()
            .min_by_key(|c| policy_action_key(&battle, c, policy))
        else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&cmd)?;
        commands.push(cmd);
    }
    let score = if battle.outcome == Outcome::Victory {
        EvalScore::victory(battle.av_micros)
    } else if budget_exhausted {
        EvalScore::aborted_from(&battle)
    } else {
        EvalScore::completed_non_victory(&battle, total_hp)
    };
    Ok((score, commands))
}

fn run_cross_seed_nrpa(
    starts: &[Battle<'_>],
    budget: u32,
    rounds: usize,
    round_offset: usize,
    state: &mut RobustState,
) -> Result<bool, BattleError> {
    let k = starts.len();
    if budget == 0 || k == 0 {
        return Ok(false);
    }
    let level = if budget >= 2_500 { NRPA_LEVEL } else { 1 };
    let iterations = if budget >= 10_000 { NRPA_ITERATIONS } else { 8 };
    let max_threads = thread::available_parallelism()
        .map(|n| n.get().clamp(1, k))
        .unwrap_or(1);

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
        let warm_ref = if round_idx >= ROBUST_ROUNDS
            && let Some((elite, pol)) = &state.fast_elite
            && !pol.is_empty()
            && state
                .best
                .as_ref()
                .is_some_and(|b| elite.median_av() < b.mean_av_micros)
        {
            Some(pol)
        } else if round_idx > 0 && !state.learned_policy.is_empty() {
            Some(&state.learned_policy)
        } else {
            None
        };
        let cfg = CrossRoundCfg {
            round_idx,
            level,
            iterations,
            warm_policy: warm_ref,
            max_threads,
        };
        let worker_results = run_cross_seed_round(starts, &worker_budgets, &cfg, state)?;
        let mut best_nonwin_policy: Option<(EvalScore, PolicyMap)> = None;
        for best in worker_results {
            let spent = best.evaluated.min(state.budget_rem);
            state.budget_rem = state.budget_rem.saturating_sub(spent);
            remaining_pool = remaining_pool.saturating_sub(spent);
            if best.score.rank == 0 {
                if verify_worker_across_seeds(starts, &best, state)? {
                    any_improved = true;
                }
            } else if !best.policy.is_empty()
                && best_nonwin_policy
                    .as_ref()
                    .is_none_or(|(s, _)| best.score.key() < s.key())
            {
                best_nonwin_policy = Some((best.score, best.policy));
            }
        }
        if let Some((_, pol)) = best_nonwin_policy
            && state.budget_rem > 0
        {
            let cand = eval_policy_all_seeds(starts, &pol, state)?;
            if state.consider(cand, Some(&pol)) {
                any_improved = true;
            }
            if state.best.as_ref().is_none_or(|b| b.win_count == 0)
                && state.learned_policy.is_empty()
            {
                state.learned_policy = pol;
            }
        }
    }
    Ok(any_improved)
}

fn run_cross_seed_round(
    starts: &[Battle<'_>],
    worker_budgets: &[u32],
    cfg: &CrossRoundCfg<'_>,
    state: &RobustState,
) -> Result<Vec<NrpaBest>, BattleError> {
    let k = starts.len();
    let mut results = Vec::with_capacity(k);
    for batch_start in (0..k).step_by(cfg.max_threads) {
        let batch_end = (batch_start + cfg.max_threads).min(k);
        if batch_end - batch_start == 1 {
            let seed_idx = (batch_start + cfg.round_idx) % k;
            let spec = RoundSpec {
                start: &starts[seed_idx],
                round: cfg.round_idx,
                level: cfg.level,
                iterations: cfg.iterations,
                shared_best_av: state.worker_av_bound(seed_idx, k),
                total_encounter_hp: state.total_hp,
                warm_policy: cfg.warm_policy,
            };
            results.push(run_worker(&spec, batch_start, worker_budgets[batch_start])?);
            continue;
        }
        let batch: Vec<Result<NrpaBest, BattleError>> = thread::scope(|scope| {
            let handles: Vec<_> = (batch_start..batch_end)
                .map(|worker_id| {
                    let seed_idx = (worker_id + cfg.round_idx) % k;
                    let budget = worker_budgets[worker_id];
                    let spec = RoundSpec {
                        start: &starts[seed_idx],
                        round: cfg.round_idx,
                        level: cfg.level,
                        iterations: cfg.iterations,
                        shared_best_av: state.worker_av_bound(seed_idx, k),
                        total_encounter_hp: state.total_hp,
                        warm_policy: cfg.warm_policy,
                    };
                    scope.spawn(move || run_worker(&spec, worker_id, budget))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("robust NRPA worker panicked"))
                .collect()
        });
        for res in batch {
            results.push(res?);
        }
    }
    Ok(results)
}

fn verify_worker_across_seeds(
    starts: &[Battle<'_>],
    best: &NrpaBest,
    state: &mut RobustState,
) -> Result<bool, BattleError> {
    let ctx = RepairCtx {
        learned: &best.policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let mut improved = false;
    let maybe_cand = eval_template_all_seeds(starts, &best.commands, &ctx, &mut state.budget_rem)?;
    if let Some(cand) = maybe_cand
        && state.consider(cand, Some(&best.policy))
    {
        improved = true;
    }
    if !best.policy.is_empty() && state.budget_rem > 0 {
        let empty = PolicyMap::new();
        let fallback_ctx = RepairCtx {
            learned: &empty,
            fallback_policy: state.best_policy,
            total_hp: state.total_hp,
        };
        let fallback_cand =
            eval_template_all_seeds(starts, &best.commands, &fallback_ctx, &mut state.budget_rem)?;
        if let Some(cand) = fallback_cand
            && state.consider(cand, None)
        {
            improved = true;
        }
        if state.budget_rem > 0 {
            let cand = eval_policy_all_seeds(starts, &best.policy, state)?;
            if state.consider(cand, Some(&best.policy)) {
                improved = true;
            }
        }
    }
    Ok(improved)
}

fn eval_policy_all_seeds(
    starts: &[Battle<'_>],
    policy: &PolicyMap,
    state: &mut RobustState,
) -> Result<RobustCandidate, BattleError> {
    let ctx = RepairCtx {
        learned: policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let mut scores = Vec::with_capacity(starts.len());
    let mut cmds = Vec::with_capacity(starts.len());
    for start in starts {
        let (score, run_cmds) =
            evaluate_policy_on_battle(start.clone(), &ctx, u64::MAX, &mut state.budget_rem)?;
        scores.push(score);
        cmds.push(run_cmds);
    }
    Ok(RobustCandidate::from_results(scores, cmds))
}

fn eval_template_all_seeds(
    starts: &[Battle<'_>],
    template: &[Command],
    ctx: &RepairCtx<'_>,
    budget_rem: &mut u32,
) -> Result<Option<RobustCandidate>, BattleError> {
    let mut scores = Vec::with_capacity(starts.len());
    let mut commands = Vec::with_capacity(starts.len());
    for start in starts {
        let (score, cmds) =
            evaluate_template_on_battle(start.clone(), template, ctx, None, u64::MAX, budget_rem)?;
        scores.push(score);
        commands.push(cmds);
    }
    Ok(Some(RobustCandidate::from_results(scores, commands)))
}

fn run_pilot_fallback(starts: &[Battle<'_>], state: &mut RobustState) -> Result<(), BattleError> {
    let mut battle = starts[0].clone();
    let mut prefix = Vec::new();
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || state.budget_rem == 0 {
            break;
        }
        let chosen = if !state.learned_policy.is_empty() {
            pick_policy_action(&battle, &state.learned_policy)
        } else {
            pruned_actions(&battle)
                .0
                .into_iter()
                .min_by_key(|c| policy_action_key(&battle, c, state.best_policy))
        };
        let Some(cmd) = chosen else {
            break;
        };
        state.budget_rem -= 1;
        battle.apply(&cmd)?;
        prefix.push(cmd);
    }
    if battle.outcome == Outcome::Victory {
        let ctx = RepairCtx {
            learned: &state.learned_policy,
            fallback_policy: state.best_policy,
            total_hp: state.total_hp,
        };
        let maybe_cand = eval_template_all_seeds(starts, &prefix, &ctx, &mut state.budget_rem)?;
        if let Some(cand) = maybe_cand {
            state.consider(cand, None);
        }
    }
    Ok(())
}

fn build_result(seeds: &[u32], total_budget: u32, state: RobustState) -> RobustVictorySearch {
    let evaluated = total_budget.saturating_sub(state.budget_rem);
    let sample_count = seeds.len() as u32;
    let Some(best) = state.best.filter(|b| b.win_count > 0) else {
        return RobustVictorySearch {
            exact: false,
            evaluated,
            budget: total_budget,
            sample_count,
            win_count: 0,
            mean_av_micros: None,
            min_av_micros: None,
            max_av_micros: None,
            representative_seed: seeds[0],
            victory: None,
        };
    };
    let rep_idx = best.rep_idx;
    RobustVictorySearch {
        exact: false,
        evaluated,
        budget: total_budget,
        sample_count,
        win_count: best.win_count,
        mean_av_micros: Some(best.mean_av_micros),
        min_av_micros: Some(best.min_av_micros),
        max_av_micros: Some(best.max_av_micros),
        representative_seed: seeds[rep_idx],
        victory: Some(VictorySolution {
            av_micros: best.scores[rep_idx].victory_av,
            commands: best.seed_commands[rep_idx].clone(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::analysis::planner::nrpa::test_action_code;

    #[test]
    fn worker_av_bound_ignores_unaccepted_outliers_and_preserves_mean_slack() {
        let mut state = RobustState {
            best: None,
            best_policy: RolloutPolicy::GreedyLowHp,
            learned_policy: PolicyMap::new(),
            fast_elite: None,
            total_hp: 1_000,
            budget_rem: 1_000,
        };
        let uniform =
            RobustCandidate::from_results(vec![EvalScore::victory(115); 5], vec![Vec::new(); 5]);
        assert!(state.consider(uniform, None));
        assert_eq!(state.worker_av_bound(0, 5), 115);

        let mut outlier_policy = PolicyMap::new();
        outlier_policy.insert(test_action_code(1, 0, 1), 1.0);
        let outlier = RobustCandidate::from_results(
            vec![
                EvalScore::victory(100),
                EvalScore::victory(100),
                EvalScore::victory(100),
                EvalScore::victory(100),
                EvalScore::aborted(100, 10),
            ],
            vec![Vec::new(); 5],
        );
        assert!(!state.consider(outlier, Some(&outlier_policy)));
        for idx in 0..5 {
            assert_eq!(state.worker_av_bound(idx, 5), 115);
        }
        assert!(state.learned_policy.is_empty());

        let runner_up = RobustCandidate::from_results(
            vec![
                EvalScore::victory(105),
                EvalScore::victory(105),
                EvalScore::victory(105),
                EvalScore::victory(105),
                EvalScore::victory(163),
            ],
            vec![Vec::new(); 5],
        );
        assert!(!state.consider(runner_up, Some(&outlier_policy)));
        assert_eq!(state.best.as_ref().unwrap().mean_av_micros, 115);
        assert_eq!(state.worker_av_bound(0, 5), 115);
        assert_eq!(state.fast_elite.as_ref().unwrap().0.median_av(), 105);

        let asymmetric = RobustCandidate::from_results(
            vec![
                EvalScore::victory(104),
                EvalScore::victory(106),
                EvalScore::victory(109),
                EvalScore::victory(112),
                EvalScore::victory(114),
            ],
            vec![Vec::new(); 5],
        );
        assert!(state.consider(asymmetric, None));
        assert_eq!(state.worker_av_bound(0, 5), 109);
        assert_eq!(state.worker_av_bound(4, 5), 114);
    }
}
