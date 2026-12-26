//! Multi-seed LNS refinement for dummy DPR maximization (one-step, keeps-turn burst, deferred ult).

use super::{
    DprBaseline, DprCandidate, DprScore, DprState, eval_template_all_seeds, pick_repair_action,
};
use crate::{
    Action, Battle, BattleError, Command, Outcome,
    battle::analysis::planner::{
        MAX_ROLLOUT_STEPS,
        eval::primary_boss_unbroken,
        is_ultimate,
        lns::{
            DeferredUlt, InjectResult, UltTrigger, find_realigned, is_keeps_turn_command,
            try_inject_deferred,
        },
        nrpa::PolicyMap,
        policy::{planner_action_priority, pruned_actions},
        same_choice,
    },
};

const MAX_REPAIR_MISMATCHES: usize = 6;
const EVENT_LOOKAHEAD_STEPS: usize = 8;
const MAX_BURST_PRESSES: usize = 20;
const MAX_ONE_STEP_STREAK: usize = 2;

pub(super) struct DprRepairCtx<'a> {
    pub(super) learned: &'a PolicyMap,
    pub(super) fallback: DprBaseline,
    pub(super) middle_id: &'a str,
    pub(super) end_av: u64,
}

pub(super) fn run_dpr_lns(starts: &[Battle<'_>], state: &mut DprState) -> Result<(), BattleError> {
    let mut resume_cursor = 0_usize;
    let mut one_step_streak = 0_usize;
    while state.budget_rem > 0 {
        let Some((focus_idx, focus_dmg, template, rep_idx, rep_dmg, rep_template)) =
            state.best.as_ref().map(|b| {
                let (f_idx, f_dmg) = choose_focus(b);
                let r_idx = b.rep_idx;
                (
                    f_idx,
                    f_dmg,
                    b.seed_commands[f_idx].clone(),
                    r_idx,
                    b.scores[r_idx].damage,
                    b.seed_commands[r_idx].clone(),
                )
            })
        else {
            break;
        };
        let learned = state.learned_policy.clone();
        if one_step_streak < MAX_ONE_STEP_STREAK {
            if let Some(at) = one_step_pass(
                starts,
                &template,
                focus_idx,
                focus_dmg,
                resume_cursor,
                &learned,
                state,
            )? {
                resume_cursor = at.saturating_sub(2);
                one_step_streak += 1;
                continue;
            }
            if focus_idx != rep_idx
                && state.budget_rem > 0
                && let Some(at) =
                    one_step_pass(starts, &rep_template, rep_idx, rep_dmg, 0, &learned, state)?
            {
                resume_cursor = at.saturating_sub(2);
                one_step_streak += 1;
                continue;
            }
        }
        if state.budget_rem == 0 {
            break;
        }
        if let Some(at) = burst_pass(starts, &template, focus_idx, focus_dmg, &learned, state)? {
            resume_cursor = at.saturating_sub(2);
            one_step_streak = 0;
            continue;
        }
        if state.budget_rem == 0 {
            break;
        }
        if let Some(at) = ult_shift_pass(starts, &template, focus_idx, focus_dmg, &learned, state)?
        {
            resume_cursor = at.saturating_sub(2);
            one_step_streak = 0;
            continue;
        }
        if focus_idx != rep_idx
            && state.budget_rem > 0
            && let Some(at) =
                ult_shift_pass(starts, &rep_template, rep_idx, rep_dmg, &learned, state)?
        {
            resume_cursor = at.saturating_sub(2);
            one_step_streak = 0;
            continue;
        }
        if one_step_streak >= MAX_ONE_STEP_STREAK {
            one_step_streak = 0;
            continue;
        }
        break;
    }
    Ok(())
}

fn choose_focus(cand: &DprCandidate) -> (usize, u64) {
    if cand.max_damage > cand.min_damage
        && let Some((idx, score)) = cand
            .scores
            .iter()
            .enumerate()
            .min_by_key(|&(i, s)| (s.damage, i))
    {
        return (idx, score.damage);
    }
    (cand.rep_idx, cand.scores[cand.rep_idx].damage)
}

fn snapshot_states<'a>(
    start: &Battle<'a>,
    commands: &[Command],
    end_av: u64,
    budget_rem: &mut u32,
) -> Result<Vec<Battle<'a>>, BattleError> {
    let mut states = Vec::with_capacity(commands.len());
    let mut battle = start.clone();
    for cmd in commands {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= end_av || *budget_rem == 0 {
            break;
        }
        states.push(battle.clone());
        *budget_rem -= 1;
        battle.apply(cmd)?;
    }
    Ok(states)
}

#[allow(clippy::too_many_arguments)]
fn one_step_pass(
    starts: &[Battle<'_>],
    template: &[Command],
    focus_idx: usize,
    focus_dmg: u64,
    resume_cursor: usize,
    learned: &PolicyMap,
    state: &mut DprState,
) -> Result<Option<usize>, BattleError> {
    if template.is_empty() {
        return Ok(None);
    }
    let states = snapshot_states(
        &starts[focus_idx],
        template,
        state.end_av,
        &mut state.budget_rem,
    )?;
    if states.is_empty() {
        return Ok(None);
    }
    let middle_id = state.middle_id.clone();
    let repair = DprRepairCtx {
        learned,
        fallback: state.best_baseline,
        middle_id: &middle_id,
        end_av: state.end_av,
    };
    let cursor = resume_cursor.min(states.len() - 1);
    for offset in 0..states.len() {
        let step_idx = (cursor + offset) % states.len();
        if state.budget_rem == 0 {
            break;
        }
        let (battle, base_cmd) = (&states[step_idx], &template[step_idx]);
        let prefix = &template[..step_idx];
        let suffix = &template[step_idx + 1..];
        let (actions, _) = pruned_actions(battle);
        for alt in actions {
            if same_choice(&alt, base_cmd) || state.budget_rem == 0 {
                continue;
            }
            let mut next = battle.clone();
            state.budget_rem -= 1;
            next.apply(&alt)?;
            let (score, tail) =
                evaluate_dpr_template(next, suffix, &repair, None, &mut state.budget_rem)?;
            if score.completed && score.damage > focus_dmg && state.budget_rem > 0 {
                let mut full = Vec::with_capacity(prefix.len() + 1 + tail.len());
                full.extend_from_slice(prefix);
                full.push(alt);
                full.extend(tail);
                let cand = eval_template_all_seeds(starts, &full, &repair, &mut state.budget_rem)?;
                if state.consider(cand, None) {
                    return Ok(Some(step_idx));
                }
            }
        }
    }
    Ok(None)
}

fn burst_pass(
    starts: &[Battle<'_>],
    template: &[Command],
    focus_idx: usize,
    focus_dmg: u64,
    learned: &PolicyMap,
    state: &mut DprState,
) -> Result<Option<usize>, BattleError> {
    if template.is_empty() {
        return Ok(None);
    }
    let states = snapshot_states(
        &starts[focus_idx],
        template,
        state.end_av,
        &mut state.budget_rem,
    )?;
    let middle_id = state.middle_id.clone();
    let repair = DprRepairCtx {
        learned,
        fallback: state.best_baseline,
        middle_id: &middle_id,
        end_av: state.end_av,
    };
    let mut idx = 0_usize;
    while idx < states.len() && state.budget_rem > 0 {
        let battle = &states[idx];
        let cmd = &template[idx];
        let Some(actor) = battle.ordinary_actor else {
            idx += 1;
            continue;
        };
        if battle.plan.units[actor].id != cmd.actor_id
            || is_ultimate(cmd.action)
            || !battle
                .mechanics(actor)
                .is_some_and(|r| r.keeps_turn(Action::Skill))
        {
            idx += 1;
            continue;
        }
        let actor_id = battle.plan.units[actor].id.as_str();
        let start_av = battle.av_micros;
        let mut pos = idx;
        let mut skill_target = None;
        while pos < states.len()
            && template[pos].actor_id == actor_id
            && template[pos].action == Action::Skill
            && states[pos].ordinary_actor == Some(actor)
            && states[pos].av_micros == start_av
        {
            if skill_target.is_none() {
                skill_target = template[pos].target_id.clone();
            }
            pos += 1;
        }
        let current_k = pos - idx;
        let finisher_idx = if pos < states.len()
            && template[pos].actor_id == actor_id
            && states[pos].ordinary_actor == Some(actor)
            && states[pos].av_micros == start_av
            && !is_ultimate(template[pos].action)
        {
            pos
        } else if current_k > 0 {
            pos - 1
        } else {
            idx += 1;
            continue;
        };
        let counts = probe_burst_counts(
            battle,
            actor,
            actor_id,
            skill_target.as_deref(),
            current_k,
            state.end_av,
            &mut state.budget_rem,
        )?;
        let prefix = &template[..idx];
        let suffix = &template[finisher_idx + 1..];
        for target_k in counts {
            if state.budget_rem == 0 {
                break;
            }
            let Some((next, mut branch)) = run_burst_prefix(
                battle,
                actor,
                actor_id,
                skill_target.as_deref(),
                target_k,
                prefix,
                state.end_av,
                &mut state.budget_rem,
            )?
            else {
                continue;
            };
            let (score, tail) =
                evaluate_dpr_template(next, suffix, &repair, None, &mut state.budget_rem)?;
            if score.completed && score.damage > focus_dmg && state.budget_rem > 0 {
                branch.extend(tail);
                let cand =
                    eval_template_all_seeds(starts, &branch, &repair, &mut state.budget_rem)?;
                if state.consider(cand, None) {
                    return Ok(Some(idx));
                }
            }
        }
        idx = finisher_idx + 1;
    }
    Ok(None)
}

fn probe_burst_counts(
    start: &Battle<'_>,
    actor: usize,
    actor_id: &str,
    preferred_target: Option<&str>,
    current_k: usize,
    end_av: u64,
    budget_rem: &mut u32,
) -> Result<Vec<usize>, BattleError> {
    let can_zero = find_finisher(start, actor_id).is_some();
    let mut probe = start.clone();
    let mut k_max = 0_usize;
    let mut k_free = None;
    let mut k_leave_2 = None;
    let mut k_leave_1 = None;
    for k in 1..=MAX_BURST_PRESSES {
        if *budget_rem == 0
            || probe.outcome != Outcome::Ongoing
            || probe.av_micros >= end_av
            || probe.ordinary_actor != Some(actor)
        {
            break;
        }
        let Some(cmd) = find_skill(&probe, actor_id, preferred_target) else {
            break;
        };
        let had_free = probe
            .mechanics(actor)
            .is_some_and(|r| r.planner_skill_has_free_resource(&probe, actor));
        *budget_rem -= 1;
        probe.apply(&cmd)?;
        k_max = k;
        let has_free = probe
            .mechanics(actor)
            .is_some_and(|r| r.planner_skill_has_free_resource(&probe, actor));
        if had_free && !has_free && k_free.is_none() {
            k_free = Some(k);
        }
        if !has_free {
            if probe.skill_points >= 2 {
                k_leave_2 = Some(k);
            }
            if probe.skill_points >= 1 {
                k_leave_1 = Some(k);
            }
        }
    }
    if k_max <= 1 {
        return Ok(Vec::new());
    }
    let mut counts = Vec::with_capacity(5);
    for c in [
        Some(k_max),
        k_leave_1,
        k_leave_2,
        k_free,
        can_zero.then_some(0),
    ]
    .into_iter()
    .flatten()
    {
        if c != current_k && !counts.contains(&c) {
            counts.push(c);
        }
    }
    Ok(counts)
}

#[allow(clippy::too_many_arguments)]
fn run_burst_prefix<'a>(
    start: &Battle<'a>,
    actor: usize,
    actor_id: &str,
    preferred_target: Option<&str>,
    target_k: usize,
    prefix: &[Command],
    end_av: u64,
    budget_rem: &mut u32,
) -> Result<Option<(Battle<'a>, Vec<Command>)>, BattleError> {
    let mut next = start.clone();
    let mut branch = Vec::with_capacity(prefix.len() + target_k + 1);
    branch.extend_from_slice(prefix);
    for _ in 0..target_k {
        if *budget_rem == 0
            || next.outcome != Outcome::Ongoing
            || next.av_micros >= end_av
            || next.ordinary_actor != Some(actor)
        {
            return Ok(None);
        }
        let Some(cmd) = find_skill(&next, actor_id, preferred_target) else {
            return Ok(None);
        };
        *budget_rem -= 1;
        next.apply(&cmd)?;
        branch.push(cmd);
    }
    if next.outcome == Outcome::Ongoing
        && next.av_micros < end_av
        && next.ordinary_actor == Some(actor)
    {
        if *budget_rem == 0 {
            return Ok(None);
        }
        let Some(finisher) = find_finisher(&next, actor_id) else {
            return Ok(None);
        };
        *budget_rem -= 1;
        next.apply(&finisher)?;
        branch.push(finisher);
    }
    Ok(Some((next, branch)))
}

fn find_skill(battle: &Battle<'_>, actor_id: &str, preferred: Option<&str>) -> Option<Command> {
    let (actions, _) = pruned_actions(battle);
    if let Some(target) = preferred
        && let Some(cmd) = actions.iter().find(|c| {
            c.actor_id == actor_id
                && c.action == Action::Skill
                && c.target_id.as_deref() == Some(target)
        })
    {
        return Some(cmd.clone());
    }
    actions
        .into_iter()
        .find(|c| c.actor_id == actor_id && c.action == Action::Skill)
}

fn find_finisher(battle: &Battle<'_>, actor_id: &str) -> Option<Command> {
    pruned_actions(battle)
        .0
        .into_iter()
        .find(|c| c.actor_id == actor_id && c.action != Action::Skill && !is_ultimate(c.action))
}

fn ult_shift_pass(
    starts: &[Battle<'_>],
    template: &[Command],
    focus_idx: usize,
    focus_dmg: u64,
    learned: &PolicyMap,
    state: &mut DprState,
) -> Result<Option<usize>, BattleError> {
    let middle_id = state.middle_id.clone();
    let repair = DprRepairCtx {
        learned,
        fallback: state.best_baseline,
        middle_id: &middle_id,
        end_av: state.end_av,
    };
    let mut battle = starts[focus_idx].clone();
    let mut prefix = Vec::with_capacity(template.len());
    for (step_idx, base_cmd) in template.iter().enumerate() {
        if battle.outcome != Outcome::Ongoing
            || battle.av_micros >= state.end_av
            || state.budget_rem == 0
        {
            break;
        }
        if is_ultimate(base_cmd.action) {
            let (actions, _) = pruned_actions(&battle);
            let mut non_ults: Vec<Command> = actions
                .into_iter()
                .filter(|c| !is_ultimate(c.action))
                .collect();
            non_ults.sort_by_key(|c| planner_action_priority(&battle, c));
            non_ults.truncate(2);
            let suffix = &template[step_idx + 1..];
            for alt in non_ults {
                if state.budget_rem == 0 {
                    break;
                }
                let mut next = battle.clone();
                state.budget_rem -= 1;
                next.apply(&alt)?;
                if next.outcome != Outcome::Ongoing || next.av_micros >= state.end_av {
                    continue;
                }
                let start_wave = next.wave_index;
                let start_boss_broken = !primary_boss_unbroken(&next);
                for trigger in [
                    UltTrigger::AfterSteps(1),
                    UltTrigger::AfterSteps(2),
                    UltTrigger::AfterSteps(3),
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
                    let (score, tail) = evaluate_dpr_template(
                        next.clone(),
                        suffix,
                        &repair,
                        Some(deferred),
                        &mut state.budget_rem,
                    )?;
                    if score.completed && score.damage > focus_dmg && state.budget_rem > 0 {
                        let mut full = Vec::with_capacity(prefix.len() + 1 + tail.len());
                        full.extend_from_slice(&prefix);
                        full.push(alt.clone());
                        full.extend(tail);
                        let cand =
                            eval_template_all_seeds(starts, &full, &repair, &mut state.budget_rem)?;
                        if state.consider(cand, None) {
                            return Ok(Some(step_idx));
                        }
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

pub(super) fn evaluate_dpr_template(
    mut battle: Battle<'_>,
    template: &[Command],
    ctx: &DprRepairCtx<'_>,
    mut deferred: Option<DeferredUlt>,
    budget_rem: &mut u32,
) -> Result<(DprScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(template.len() + 8);
    let mut cursor = 0_usize;
    let mut mismatches = 0_usize;
    let mut keeps_turn_repairs = 0_usize;
    let mut steps_elapsed = 0_usize;
    let mut budget_exhausted = false;

    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= ctx.end_av {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let legal = battle.legal_actions();
        if legal.is_empty() {
            break;
        }
        if let Some(res) = try_inject_deferred(&battle, &legal, &mut deferred, steps_elapsed) {
            if matches!(res, InjectResult::SkipDuplicate) {
                return Ok((DprScore::worst(), commands));
            }
            if let InjectResult::Command(chosen) = res {
                *budget_rem -= 1;
                battle.apply(&chosen)?;
                commands.push(chosen);
                steps_elapsed += 1;
                continue;
            }
        }
        let chosen = if mismatches < MAX_REPAIR_MISMATCHES && cursor < template.len() {
            if let Some((cmd, next_cursor)) = find_dpr_realigned(&battle, &legal, template, cursor)
            {
                cursor = next_cursor;
                keeps_turn_repairs = 0;
                Some(cmd)
            } else {
                let picked = pick_repair_action(&battle, ctx);
                if picked
                    .as_ref()
                    .is_some_and(|c| is_keeps_turn_command(&battle, c))
                    && keeps_turn_repairs < 20
                {
                    keeps_turn_repairs += 1;
                } else {
                    mismatches += 1;
                    cursor += 1;
                }
                picked
            }
        } else {
            pick_repair_action(&battle, ctx)
        };
        let Some(command) = chosen else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&command)?;
        commands.push(command);
        steps_elapsed += 1;
    }
    Ok((
        DprScore {
            completed: !budget_exhausted,
            damage: battle.dummy_damage_total(),
        },
        commands,
    ))
}

pub(super) fn evaluate_dpr_policy(
    mut battle: Battle<'_>,
    ctx: &DprRepairCtx<'_>,
    budget_rem: &mut u32,
) -> Result<(DprScore, Vec<Command>), BattleError> {
    let mut commands = Vec::with_capacity(64);
    let mut budget_exhausted = false;
    for _ in 0..MAX_ROLLOUT_STEPS {
        if battle.outcome != Outcome::Ongoing || battle.av_micros >= ctx.end_av {
            break;
        }
        if *budget_rem == 0 {
            budget_exhausted = true;
            break;
        }
        let Some(command) = pick_repair_action(&battle, ctx) else {
            break;
        };
        *budget_rem -= 1;
        battle.apply(&command)?;
        commands.push(command);
    }
    Ok((
        DprScore {
            completed: !budget_exhausted,
            damage: battle.dummy_damage_total(),
        },
        commands,
    ))
}

fn find_dpr_realigned(
    battle: &Battle<'_>,
    legal: &[Command],
    base_suffix: &[Command],
    cursor: usize,
) -> Option<(Command, usize)> {
    if let Some(found) = find_realigned(battle, legal, base_suffix, cursor) {
        return Some(found);
    }
    for lookahead in 3..=4 {
        let Some(candidate) = base_suffix.get(cursor + lookahead) else {
            break;
        };
        if let Some(matched) = legal.iter().find(|cmd| same_choice(cmd, candidate)) {
            return Some((matched.clone(), cursor + lookahead + 1));
        }
    }
    None
}
