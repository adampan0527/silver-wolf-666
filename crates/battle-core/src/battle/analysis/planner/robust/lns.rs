//! Multi-seed LNS refinement with strict worst-seed bounds and fast-elite outlier rescue.

use super::{
    super::{
        eval::{EvalScore, primary_boss_unbroken},
        is_ultimate,
        lns::{
            DeferredUlt, RepairCtx, UltTrigger, complementary_policy, evaluate_policy_on_battle,
            evaluate_template_on_battle,
        },
        nrpa::PolicyMap,
        policy::{planner_action_priority, pruned_actions},
        same_choice,
    },
    POLISH_MIN_LEFTOVER, RobustCandidate, RobustState,
};
use crate::{Battle, BattleError, Command, Outcome};

const EVENT_LOOKAHEAD_STEPS: usize = 8;

struct EvalSeedsCtx<'a> {
    focus_idx: usize,
    focus_score: EvalScore,
    focus_commands: Vec<Command>,
    repair: &'a RepairCtx<'a>,
    current_best: Option<&'a RobustCandidate>,
}

pub(in super::super) struct FocusTarget<'a> {
    pub(in super::super) template: &'a [Command],
    pub(in super::super) focus_idx: usize,
    pub(in super::super) focus_bound: u64,
    pub(in super::super) policy: &'a PolicyMap,
    pub(in super::super) accept_policy: Option<&'a PolicyMap>,
}

pub(in super::super) struct BranchEval<'a> {
    pub(in super::super) starts: &'a [Battle<'a>],
    pub(in super::super) focus_idx: usize,
    pub(in super::super) focus_bound: u64,
    pub(in super::super) repair: &'a RepairCtx<'a>,
    pub(in super::super) accept_policy: Option<&'a PolicyMap>,
    pub(in super::super) try_complementary: bool,
}

pub(super) fn run_robust_lns(
    starts: &[Battle<'_>],
    state: &mut RobustState,
) -> Result<(), BattleError> {
    rescue_fast_elite(starts, state)?;
    let mut resume_cursor = 0_usize;
    while state.budget_rem > 0 {
        let Some((focus_idx, focus_bound, template, rep_idx, rep_av, rep_template)) =
            state.best.as_ref().filter(|b| b.win_count > 0).map(|b| {
                let (f_idx, f_bound) = choose_focus(b);
                let r_idx = b.rep_idx;
                (
                    f_idx,
                    f_bound,
                    b.seed_commands[f_idx].clone(),
                    r_idx,
                    b.scores[r_idx].victory_av,
                    b.seed_commands[r_idx].clone(),
                )
            })
        else {
            break;
        };
        let learned = state.learned_policy.clone();
        let focus_target = FocusTarget {
            template: &template,
            focus_idx,
            focus_bound,
            policy: &learned,
            accept_policy: None,
        };
        if let Some(improved_at) =
            one_step_on_template(starts, &focus_target, resume_cursor, state)?
        {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if focus_idx != rep_idx && state.budget_rem > 0 {
            let rep_target = FocusTarget {
                template: &rep_template,
                focus_idx: rep_idx,
                focus_bound: rep_av,
                policy: &learned,
                accept_policy: None,
            };
            if let Some(improved_at) = one_step_on_template(starts, &rep_target, 0, state)? {
                resume_cursor = improved_at.saturating_sub(2);
                continue;
            }
        }
        if state.budget_rem == 0 {
            break;
        }
        if let Some(improved_at) =
            super::super::burst::run_robust_burst_pass(starts, &focus_target, state)?
        {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if focus_idx != rep_idx && state.budget_rem > 0 {
            let rep_target = FocusTarget {
                template: &rep_template,
                focus_idx: rep_idx,
                focus_bound: rep_av,
                policy: &learned,
                accept_policy: None,
            };
            if let Some(improved_at) =
                super::super::burst::run_robust_burst_pass(starts, &rep_target, state)?
            {
                resume_cursor = improved_at.saturating_sub(2);
                continue;
            }
        }
        if state.budget_rem == 0 {
            break;
        }
        if let Some(improved_at) = ult_shift_on_template(starts, &focus_target, state)? {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        if state.budget_rem <= POLISH_MIN_LEFTOVER {
            break;
        }
        let two_step_cap = state.budget_rem - POLISH_MIN_LEFTOVER;
        let saved = POLISH_MIN_LEFTOVER;
        state.budget_rem = two_step_cap;
        let res = robust_two_step_pass(starts, &focus_target, state);
        state.budget_rem = state.budget_rem.saturating_add(saved);
        if let Some(improved_at) = res? {
            resume_cursor = improved_at.saturating_sub(2);
            continue;
        }
        break;
    }
    Ok(())
}

fn rescue_fast_elite(starts: &[Battle<'_>], state: &mut RobustState) -> Result<(), BattleError> {
    let Some((elite, elite_pol)) = state.fast_elite.take() else {
        return Ok(());
    };
    if state
        .best
        .as_ref()
        .is_none_or(|b| elite.median_av() >= b.mean_av_micros)
        || state.budget_rem == 0
    {
        return Ok(());
    }
    let rescue_cap = (state.budget_rem / 3).max(4_000).min(state.budget_rem);
    let saved = state.budget_rem - rescue_cap;
    state.budget_rem = rescue_cap;
    let (focus_idx, focus_bound) = choose_focus(&elite);
    let target = FocusTarget {
        template: &elite.seed_commands[focus_idx],
        focus_idx,
        focus_bound,
        policy: &elite_pol,
        accept_policy: (!elite_pol.is_empty()).then_some(&elite_pol),
    };
    let res = (|| -> Result<bool, BattleError> {
        if one_step_on_template(starts, &target, 0, state)?.is_some() {
            return Ok(true);
        }
        if state.budget_rem > 0 && ult_shift_on_template(starts, &target, state)?.is_some() {
            return Ok(true);
        }
        Ok(false)
    })();
    state.budget_rem = state.budget_rem.saturating_add(saved);
    if !res? {
        state.fast_elite = Some((elite, elite_pol));
    }
    Ok(())
}

fn choose_focus(cand: &RobustCandidate) -> (usize, u64) {
    if let Some((idx, _)) = cand
        .scores
        .iter()
        .enumerate()
        .find(|(_, score)| score.rank != 0)
    {
        return (idx, u64::MAX);
    }
    if cand.max_av_micros > cand.min_av_micros
        && let Some((idx, score)) = cand
            .scores
            .iter()
            .enumerate()
            .max_by_key(|&(i, s)| (s.victory_av, std::cmp::Reverse(i)))
    {
        return (idx, score.victory_av);
    }
    (cand.rep_idx, cand.scores[cand.rep_idx].victory_av)
}

fn one_step_on_template(
    starts: &[Battle<'_>],
    target: &FocusTarget<'_>,
    resume_cursor: usize,
    state: &mut RobustState,
) -> Result<Option<usize>, BattleError> {
    if target.template.is_empty() {
        return Ok(None);
    }
    let states = snapshot_states(
        &starts[target.focus_idx],
        target.template,
        &mut state.budget_rem,
    )?;
    if states.is_empty() {
        return Ok(None);
    }
    let repair = RepairCtx {
        learned: target.policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let cursor = resume_cursor.min(states.len() - 1);

    for offset in 0..states.len() {
        let step_idx = (cursor + offset) % states.len();
        if state.budget_rem == 0 {
            break;
        }
        let (battle, base_cmd) = (&states[step_idx], &target.template[step_idx]);
        let prefix = &target.template[..step_idx];
        let suffix = &target.template[step_idx + 1..];
        let (actions, _) = pruned_actions(battle);
        for alt in actions {
            if same_choice(&alt, base_cmd) || state.budget_rem == 0 {
                continue;
            }
            let try_comp = is_ultimate(alt.action) || is_ultimate(base_cmd.action);
            let mut next = battle.clone();
            state.budget_rem -= 1;
            next.apply(&alt)?;
            let mut branch_prefix = Vec::with_capacity(prefix.len() + 1);
            branch_prefix.extend_from_slice(prefix);
            branch_prefix.push(alt);
            let spec = BranchEval {
                starts,
                focus_idx: target.focus_idx,
                focus_bound: target.focus_bound,
                repair: &repair,
                accept_policy: target.accept_policy,
                try_complementary: try_comp,
            };
            if try_branch_variants(&spec, next, &branch_prefix, suffix, state)? {
                return Ok(Some(step_idx));
            }
        }
    }
    Ok(None)
}

pub(in super::super) fn try_branch_variants(
    spec: &BranchEval<'_>,
    next: Battle<'_>,
    branch_prefix: &[Command],
    rem_suffix: &[Command],
    state: &mut RobustState,
) -> Result<bool, BattleError> {
    if next.outcome == Outcome::Victory {
        return verify_variant(
            spec,
            EvalScore::victory(next.av_micros),
            branch_prefix,
            Vec::new(),
            spec.repair,
            state,
        );
    }
    if next.outcome != Outcome::Ongoing || next.av_micros >= spec.focus_bound {
        return Ok(false);
    }
    if state.budget_rem > 0 {
        let (score, tail) = evaluate_template_on_battle(
            next.clone(),
            rem_suffix,
            spec.repair,
            None,
            spec.focus_bound,
            &mut state.budget_rem,
        )?;
        if verify_variant(spec, score, branch_prefix, tail, spec.repair, state)? {
            return Ok(true);
        }
    }
    if state.budget_rem > 0 {
        let (score, tail) = evaluate_policy_on_battle(
            next.clone(),
            spec.repair,
            spec.focus_bound,
            &mut state.budget_rem,
        )?;
        if verify_variant(spec, score, branch_prefix, tail, spec.repair, state)? {
            return Ok(true);
        }
    }
    if spec.try_complementary && state.budget_rem > 0 {
        let empty = PolicyMap::new();
        let comp_ctx = RepairCtx {
            learned: &empty,
            fallback_policy: complementary_policy(spec.repair.fallback_policy),
            total_hp: spec.repair.total_hp,
        };
        let (score, tail) =
            evaluate_policy_on_battle(next, &comp_ctx, spec.focus_bound, &mut state.budget_rem)?;
        let no_pol = BranchEval {
            starts: spec.starts,
            focus_idx: spec.focus_idx,
            focus_bound: spec.focus_bound,
            repair: &comp_ctx,
            accept_policy: None,
            try_complementary: false,
        };
        if verify_variant(&no_pol, score, branch_prefix, tail, &comp_ctx, state)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn verify_variant(
    spec: &BranchEval<'_>,
    focus_score: EvalScore,
    branch_prefix: &[Command],
    tail: Vec<Command>,
    repair: &RepairCtx<'_>,
    state: &mut RobustState,
) -> Result<bool, BattleError> {
    if focus_score.rank != 0 || focus_score.victory_av >= spec.focus_bound {
        return Ok(false);
    }
    let mut full = Vec::with_capacity(branch_prefix.len() + tail.len());
    full.extend_from_slice(branch_prefix);
    full.extend(tail);
    let eval_ctx = EvalSeedsCtx {
        focus_idx: spec.focus_idx,
        focus_score,
        focus_commands: full,
        repair,
        current_best: state.best.as_ref(),
    };
    if let Some(cand) = eval_remaining_seeds(spec.starts, eval_ctx, &mut state.budget_rem)?
        && state.consider(cand, spec.accept_policy)
    {
        return Ok(true);
    }
    Ok(false)
}

fn ult_shift_on_template(
    starts: &[Battle<'_>],
    target: &FocusTarget<'_>,
    state: &mut RobustState,
) -> Result<Option<usize>, BattleError> {
    let repair = RepairCtx {
        learned: target.policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let mut battle = starts[target.focus_idx].clone();
    let mut prefix = Vec::with_capacity(target.template.len());

    for (step_idx, base_cmd) in target.template.iter().enumerate() {
        if battle.outcome != Outcome::Ongoing || state.budget_rem == 0 {
            break;
        }
        if is_ultimate(base_cmd.action) {
            let mut non_ults: Vec<Command> = pruned_actions(&battle)
                .0
                .into_iter()
                .filter(|cmd| !is_ultimate(cmd.action))
                .collect();
            non_ults.sort_by_key(|cmd| planner_action_priority(&battle, cmd));
            non_ults.truncate(2);
            let suffix = &target.template[step_idx + 1..];
            for alt in non_ults {
                if state.budget_rem == 0 {
                    break;
                }
                let mut next = battle.clone();
                state.budget_rem -= 1;
                next.apply(&alt)?;
                if next.outcome != Outcome::Ongoing || next.av_micros >= target.focus_bound {
                    continue;
                }
                let start_wave = next.wave_index;
                let start_boss_broken = !primary_boss_unbroken(&next);
                for trigger in [
                    UltTrigger::AfterSteps(1),
                    UltTrigger::AfterSteps(2),
                    UltTrigger::FirstEventWindow {
                        max_lookahead: EVENT_LOOKAHEAD_STEPS,
                    },
                ] {
                    if state.budget_rem == 0 {
                        break;
                    }
                    let deferred = DeferredUlt {
                        actor_id: base_cmd.actor_id.clone(),
                        action: base_cmd.action,
                        orig_target_id: base_cmd.target_id.clone(),
                        trigger,
                        start_wave,
                        start_boss_broken,
                    };
                    let (score, tail) = evaluate_template_on_battle(
                        next.clone(),
                        suffix,
                        &repair,
                        Some(deferred),
                        target.focus_bound,
                        &mut state.budget_rem,
                    )?;
                    if score.rank != 0 || score.victory_av >= target.focus_bound {
                        continue;
                    }
                    let mut full_cmds = Vec::with_capacity(prefix.len() + 1 + tail.len());
                    full_cmds.extend_from_slice(&prefix);
                    full_cmds.push(alt.clone());
                    full_cmds.extend(tail);
                    let eval_ctx = EvalSeedsCtx {
                        focus_idx: target.focus_idx,
                        focus_score: score,
                        focus_commands: full_cmds,
                        repair: &repair,
                        current_best: state.best.as_ref(),
                    };
                    if let Some(cand) =
                        eval_remaining_seeds(starts, eval_ctx, &mut state.budget_rem)?
                        && state.consider(cand, target.accept_policy)
                    {
                        return Ok(Some(step_idx));
                    }
                }
            }
        }
        if state.budget_rem == 0 {
            break;
        }
        state.budget_rem -= 1;
        battle.apply(base_cmd)?;
        prefix.push(base_cmd.clone());
    }
    Ok(None)
}

fn robust_two_step_pass(
    starts: &[Battle<'_>],
    target: &FocusTarget<'_>,
    state: &mut RobustState,
) -> Result<Option<usize>, BattleError> {
    let repair = RepairCtx {
        learned: target.policy,
        fallback_policy: state.best_policy,
        total_hp: state.total_hp,
    };
    let spec = BranchEval {
        starts,
        focus_idx: target.focus_idx,
        focus_bound: target.focus_bound,
        repair: &repair,
        accept_policy: target.accept_policy,
        try_complementary: false,
    };
    let mut battle = starts[target.focus_idx].clone();
    let mut prefix = Vec::with_capacity(target.template.len());

    for (step_idx, base_cmd) in target.template.iter().enumerate() {
        if battle.outcome != Outcome::Ongoing || state.budget_rem == 0 {
            break;
        }
        let suffix = &target.template[step_idx + 1..];
        let rem_suffix = if suffix.is_empty() { &[] } else { &suffix[1..] };
        let (first_actions, _) = pruned_actions(&battle);
        for a1 in first_actions {
            if same_choice(&a1, base_cmd) || state.budget_rem == 0 {
                continue;
            }
            let mut b1 = battle.clone();
            state.budget_rem -= 1;
            b1.apply(&a1)?;
            if b1.outcome != Outcome::Ongoing || b1.av_micros >= target.focus_bound {
                continue;
            }
            prefix.push(a1);
            let (second_actions, _) = pruned_actions(&b1);
            for a2 in second_actions {
                if state.budget_rem == 0 {
                    break;
                }
                let mut b2 = b1.clone();
                state.budget_rem -= 1;
                b2.apply(&a2)?;
                prefix.push(a2);
                let improved = try_branch_variants(&spec, b2, &prefix, rem_suffix, state)?;
                prefix.pop();
                if improved {
                    return Ok(Some(step_idx));
                }
            }
            prefix.pop();
        }
        if state.budget_rem == 0 {
            break;
        }
        state.budget_rem -= 1;
        battle.apply(base_cmd)?;
        prefix.push(base_cmd.clone());
    }
    Ok(None)
}

fn eval_remaining_seeds(
    starts: &[Battle<'_>],
    ctx: EvalSeedsCtx<'_>,
    budget_rem: &mut u32,
) -> Result<Option<RobustCandidate>, BattleError> {
    let k = starts.len();
    let all_win = ctx.current_best.is_some_and(|b| b.win_count == k as u32);
    let best_av_sum = ctx.current_best.map_or(u64::MAX, |b| b.av_sum);
    let mut scores = vec![EvalScore::worst(); k];
    let mut commands = vec![Vec::new(); k];
    let mut running_av = ctx.focus_score.victory_av;
    scores[ctx.focus_idx] = ctx.focus_score;
    commands[ctx.focus_idx] = ctx.focus_commands.clone();

    if all_win && running_av > best_av_sum {
        return Ok(None);
    }

    for (idx, start) in starts.iter().enumerate() {
        if idx == ctx.focus_idx {
            continue;
        }
        let av_bound = if all_win {
            best_av_sum.saturating_sub(running_av).saturating_add(1)
        } else {
            u64::MAX
        };
        let (score, cmds) = evaluate_template_on_battle(
            start.clone(),
            &ctx.focus_commands,
            ctx.repair,
            None,
            av_bound,
            budget_rem,
        )?;
        if all_win {
            if score.rank != 0 {
                return Ok(None);
            }
            running_av = running_av.saturating_add(score.victory_av);
            if running_av > best_av_sum {
                return Ok(None);
            }
        }
        scores[idx] = score;
        commands[idx] = cmds;
    }
    Ok(Some(RobustCandidate::from_results(scores, commands)))
}

pub(in super::super) fn snapshot_states<'a>(
    start: &Battle<'a>,
    commands: &[Command],
    budget_rem: &mut u32,
) -> Result<Vec<Battle<'a>>, BattleError> {
    let mut states = Vec::with_capacity(commands.len());
    let mut battle = start.clone();
    for cmd in commands {
        if battle.outcome != Outcome::Ongoing || *budget_rem == 0 {
            break;
        }
        states.push(battle.clone());
        *budget_rem -= 1;
        battle.apply(cmd)?;
    }
    Ok(states)
}
