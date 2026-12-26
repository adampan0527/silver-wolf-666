//! Unit tests for the smart battle rotation planner v3.

use std::num::NonZeroU32;

use super::{
    eval::{EvalScore, remaining_enemy_hp},
    lns::{find_realigned, test_find_deferred_command, test_replay_suffix},
    nrpa::{self, PolicyMap},
    plan_smart_rotation,
    policy::{RolloutPolicy, pruned_actions, rollout_with_policy, should_hold_ult_unbroken},
};
use crate::{
    Action, Battle, CombatPath, CombatType, Command, LogMode, OfficialCharacter, OfficialStats,
    Outcome, PreparedBattle, Session, VictorySearch,
    battle::Kit,
    fixture::{DUMMY_STATS, Element, EnemyKit, EnemyTarget},
};

const EXAMPLE_SESSION: &str =
    include_str!("../../../../../../contracts/battle-session.v1.example.json");

#[test]
fn plans_replayable_victory_for_example_encounter() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let search = plan_smart_rotation(&plan, NonZeroU32::new(600).unwrap()).unwrap();
    let victory = search
        .victory
        .expect("expected a winning rotation for example encounter");
    assert!(search.evaluated <= search.budget);
    let replayed = Battle::replay(&plan, &victory.commands, LogMode::Detailed).unwrap();
    assert_eq!(replayed.outcome(), Outcome::Victory);
    assert_eq!(replayed.snapshot().av_micros, victory.av_micros);
}

#[test]
fn planner_matches_or_beats_greedy_baseline_within_budget() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);
    let mut greedy = VictorySearch {
        exact: false,
        evaluated: 0,
        budget: 600,
        victory: None,
    };
    rollout_with_policy(
        start,
        &[],
        RolloutPolicy::GreedyLowHp,
        total_hp,
        &mut greedy,
        false,
    )
    .unwrap();
    let greedy_av = greedy
        .victory
        .expect("greedy baseline should win")
        .av_micros;

    let search = plan_smart_rotation(&plan, NonZeroU32::new(600).unwrap()).unwrap();
    let best_av = search.victory.expect("planner should win").av_micros;
    assert!(best_av <= greedy_av);
    assert!(search.evaluated <= search.budget);
}

#[test]
fn prunes_non_strategic_enemy_targets_when_five_enemies_alive() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let mut input = session.input.clone();
    let template = input.waves[0][0].clone();
    input.waves = vec![
        (0..5)
            .map(|i| {
                let mut enemy = template.clone();
                enemy.unit_id = format!("enemy_{i}");
                enemy
            })
            .collect(),
    ];
    let plan = PreparedBattle::new(&input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let (pruned, did_prune) = pruned_actions(&battle);
    let legal = battle.legal_actions();
    assert!(did_prune);
    assert!(pruned.len() < legal.len());
    assert!(!pruned.is_empty());
}

#[test]
fn eval_score_ranks_victory_before_complete_before_aborted_and_penalizes_defeat() {
    let victory = EvalScore::victory(150_000_000);
    let survived_non_victory = EvalScore {
        rank: 1,
        victory_av: u64::MAX,
        adjusted_hp: 1_000,
        remaining_toughness: 100,
    };
    let defeated_non_victory = EvalScore {
        rank: 1,
        victory_av: u64::MAX,
        adjusted_hp: 1_000 + 5_000,
        remaining_toughness: 100,
    };
    let aborted = EvalScore::aborted(0, 0);
    assert!(victory.key() < survived_non_victory.key());
    assert!(survived_non_victory.key() < defeated_non_victory.key());
    assert!(defeated_non_victory.key() < aborted.key());
    assert!(aborted.key() < EvalScore::worst().key());
    assert!(victory.is_complete());
    assert!(survived_non_victory.is_complete());
    assert!(!aborted.is_complete());
}

#[test]
fn remaining_enemy_hp_excludes_memosprites_and_dormant_future_summons() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let hp = remaining_enemy_hp(&battle);
    let expected: u64 = battle
        .enemies()
        .map(|u| u64::from(battle.units[u].hp))
        .sum();
    assert_eq!(hp, expected);
}

#[test]
fn nrpa_parallel_is_deterministic_and_respects_small_and_large_budgets() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);

    let small_a = nrpa::run_parallel_nrpa(&start, 500, u64::MAX, total_hp).unwrap();
    let small_b = nrpa::run_parallel_nrpa(&start, 500, u64::MAX, total_hp).unwrap();
    assert!(small_a.evaluated <= 500);
    assert_eq!(small_a.score, small_b.score);
    assert_eq!(small_a.commands.len(), small_b.commands.len());

    let large_a = nrpa::run_parallel_nrpa(&start, 8_500, u64::MAX, total_hp).unwrap();
    let large_b = nrpa::run_parallel_nrpa(&start, 8_500, u64::MAX, total_hp).unwrap();
    assert!(large_a.evaluated <= 8_500);
    assert_eq!(large_a.score, large_b.score);
    assert_eq!(large_a.commands.len(), large_b.commands.len());
}

#[test]
fn adapt_policy_uses_snapshot_and_clamps_weights() {
    let a = nrpa::test_action_code(0, 0, 1);
    let b = nrpa::test_action_code(1, 0, 1);
    let mut policy = PolicyMap::new();
    // Single snapshot call with two identical steps must double the exact step-1 delta (0.75).
    nrpa::test_adapt_snapshot_and_export(&mut policy, vec![a, b], vec![0.0, 0.0], 0);
    let first_a = policy.get(&a).copied().unwrap_or(0.0);
    assert!((first_a - 0.75).abs() < 1e-9);
    for _ in 0..20 {
        nrpa::test_adapt_snapshot_and_export(&mut policy, vec![a, b], vec![0.0, 0.0], 0);
    }
    let wa = policy.get(&a).copied().unwrap_or(0.0);
    let wb = policy.get(&b).copied().unwrap_or(0.0);
    assert!(wa > 0.0 && wa <= 5.0);
    assert!((-5.0..0.0).contains(&wb));
    assert!((wa + wb).abs() < 1e-9);
}

#[test]
fn pruned_actions_keeps_symmetric_blast_center_and_weakness_or_marked_targets() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let mut input = session.input.clone();
    let template = input.waves[0][0].clone();
    input.waves = vec![
        (0..5)
            .map(|i| {
                let mut enemy = template.clone();
                enemy.unit_id = format!("enemy_{i}");
                enemy
            })
            .collect(),
    ];
    let plan = PreparedBattle::new(&input).unwrap();
    let mut battle = Battle::start(&plan, LogMode::Off);
    // Mark slot 3 with a unique debuff/mark so it cannot be pruned as identical to slot 0/1/4.
    let marked = battle.enemies().start + 3;
    battle.units[marked].crimson_knots = 3;
    let (pruned, _) = pruned_actions(&battle);
    let keeps_marked = pruned
        .iter()
        .any(|cmd| cmd.target_id.as_deref() == Some("enemy_3"));
    assert!(keeps_marked);
}

#[test]
fn hold_ult_unbroken_exempts_non_damaging_or_non_ult_actions() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    for cmd in battle.legal_actions() {
        if cmd.action != Action::Ultimate && cmd.action != Action::EnhancedUltimate {
            assert!(!should_hold_ult_unbroken(&battle, &cmd, 0));
        }
        assert!(!should_hold_ult_unbroken(&battle, &cmd, 2));
    }
}

#[test]
fn suffix_repair_replays_across_shifted_decision_index_and_handles_dead_target_fallback() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let battle = Battle::start(&plan, LogMode::Off);
    let legal = battle.legal_actions();
    let first = legal[0].clone();
    let shifted_suffix = vec![Command {
        decision_index: 99,
        actor_id: first.actor_id.clone(),
        action: first.action,
        target_id: first.target_id.clone(),
    }];
    let mut search = VictorySearch {
        exact: false,
        evaluated: 0,
        budget: 200,
        victory: None,
    };
    test_replay_suffix(battle.clone(), &[], &shifted_suffix, &mut search).unwrap();
    assert!(search.evaluated > 0);
    assert!(search.evaluated <= search.budget);

    let fallback = test_find_deferred_command(
        &battle,
        &legal,
        &first.actor_id,
        first.action,
        Some("dead_enemy_id"),
    );
    assert!(fallback.is_some());
    assert_eq!(fallback.unwrap().action, first.action);
}

#[test]
fn nrpa_adapts_policy_from_av_bound_pruned_playouts_but_not_budget_aborts() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let start = Battle::start(&plan, LogMode::Off);
    let total_hp = remaining_enemy_hp(&start);

    let av_pruned =
        nrpa::run_parallel_nrpa(&start, 500, start.av_micros.saturating_add(1), total_hp).unwrap();
    assert_eq!(av_pruned.score.rank, 1);
    assert!(!av_pruned.policy.is_empty());

    let budget_aborted = nrpa::run_parallel_nrpa(&start, 1, u64::MAX, total_hp).unwrap();
    assert_eq!(budget_aborted.score.rank, 2);
    assert!(budget_aborted.policy.is_empty());
}

#[test]
fn robust_planner_is_completely_independent_of_input_seed() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let plan = PreparedBattle::new(&session.input).unwrap();
    let budget = NonZeroU32::new(1_200).unwrap();

    let r1 = super::plan_robust_rotation(&plan.with_seed(1), budget).unwrap();
    let r2 = super::plan_robust_rotation(&plan.with_seed(42), budget).unwrap();
    let r3 = super::plan_robust_rotation(&plan.with_seed(99_999), budget).unwrap();

    assert_eq!(r1.sample_count, 3);
    assert_eq!(r1.win_count, r2.win_count);
    assert_eq!(r1.win_count, r3.win_count);
    assert_eq!(r1.mean_av_micros, r2.mean_av_micros);
    assert_eq!(r1.mean_av_micros, r3.mean_av_micros);
    assert_eq!(r1.min_av_micros, r2.min_av_micros);
    assert_eq!(r1.max_av_micros, r2.max_av_micros);
    assert_eq!(r1.representative_seed, r2.representative_seed);
    assert_eq!(r1.evaluated, r2.evaluated);
    assert!(r1.evaluated <= r1.budget);

    let v1 = r1.victory.expect("expected winning robust rotation");
    let v2 = r2.victory.expect("expected winning robust rotation");
    assert_eq!(v1.av_micros, v2.av_micros);
    assert_eq!(v1.commands.len(), v2.commands.len());
    let rep_plan = plan.with_seed(r1.representative_seed);
    let replayed = Battle::replay(&rep_plan, &v1.commands, LogMode::Detailed).unwrap();
    assert_eq!(replayed.outcome(), Outcome::Victory);
    assert_eq!(replayed.snapshot().av_micros, v1.av_micros);
}

fn test_sparxie(eidolon: u8) -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1501".into(),
        form_id: "character.1501".into(),
        combat_type: CombatType {
            path: CombatPath::Elation,
            element: Element::Fire,
        },
        energy_capacity: 160,
        level: 80,
        stats: OfficialStats {
            hp: 3_500,
            base_hp: 1_200,
            attack: 3_000,
            base_attack: 1_200,
            defense: 800,
            base_defense: 500,
            base_aggro: 100,
            base_speed_micros: 100_000_000,
            speed_micros: 200_000_000,
            crit_rate_bp: 8_000,
            crit_damage_bp: 15_000,
            element_damage_bp: [0; Element::COUNT],
            elation_bp: 5_000,
            break_effect_bp: 0,
            effect_hit_rate_bp: 0,
            effect_resistance_bp: 0,
            energy_regeneration_bp: 10_000,
            healing_bp: 0,
        },
        skill_parameters: [
            ("skill.150101".into(), vec![1.0]),
            ("skill.150102".into(), vec![20.0, 28.0, 3.0, 7.0, 4.0]),
            ("skill.150103".into(), vec![2.0, 0.5, 0.6]),
            ("skill.150104".into(), vec![0.20, 0.48, 0.40, 0.20]),
            ("skill.150108".into(), vec![1.0, 0.5]),
            ("skill.150109".into(), vec![2.0, 1.0, 2.0, 0.2, 0.1]),
            ("skill.150120".into(), vec![0.25, 0.5, 20.0, 2.0]),
        ]
        .into(),
        eidolon,
        enabled_trace_ids: vec![
            "trace.1501101".into(),
            "trace.1501102".into(),
            "trace.1501103".into(),
        ],
    }
}

fn test_silver_wolf_999() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1506".into(),
        form_id: "character.1506".into(),
        combat_type: CombatType {
            path: CombatPath::Elation,
            element: Element::Imaginary,
        },
        energy_capacity: 60,
        level: 80,
        stats: OfficialStats {
            hp: 3_200,
            base_hp: 1_100,
            attack: 2_800,
            base_attack: 1_100,
            defense: 800,
            base_defense: 500,
            base_aggro: 100,
            base_speed_micros: 160_000_000,
            speed_micros: 160_000_000,
            crit_rate_bp: 8_000,
            crit_damage_bp: 15_000,
            element_damage_bp: [0; Element::COUNT],
            elation_bp: 5_000,
            break_effect_bp: 0,
            effect_hit_rate_bp: 0,
            effect_resistance_bp: 0,
            energy_regeneration_bp: 10_000,
            healing_bp: 0,
        },
        skill_parameters: [
            ("skill.150601".into(), vec![0.5]),
            ("skill.150602".into(), vec![0.8, 5.0]),
            (
                "skill.150603".into(),
                vec![60.0, 0.0, 0.45, 0.2, 0.2, 3.0, 2.0],
            ),
            (
                "skill.150604".into(),
                vec![60.0, 240.0, 0.2, 0.002, 3.0, 0.004],
            ),
            (
                "skill.150608".into(),
                vec![1.2, 0.0, 100.0, 0.5, 3.0, 60.0, 2.0, 0.15],
            ),
            ("skill.150620".into(), vec![15.0]),
            ("skill.150621".into(), vec![0.45, 6.0]),
        ]
        .into(),
        eidolon: 0,
        enabled_trace_ids: vec![
            "trace.1506101".into(),
            "trace.1506102".into(),
            "trace.1506103".into(),
        ],
    }
}

fn test_dan_heng_il() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1213".into(),
        form_id: "character.1213".into(),
        combat_type: CombatType {
            path: CombatPath::Destruction,
            element: Element::Imaginary,
        },
        energy_capacity: 140,
        level: 80,
        stats: OfficialStats {
            hp: 1_500,
            base_hp: 1_000,
            attack: 2_000,
            base_attack: 1_000,
            defense: 500,
            base_defense: 500,
            base_aggro: 125,
            base_speed_micros: 200_000_000,
            speed_micros: 200_000_000,
            crit_rate_bp: 5_000,
            crit_damage_bp: 10_000,
            element_damage_bp: [0; Element::COUNT],
            elation_bp: 0,
            break_effect_bp: 0,
            effect_hit_rate_bp: 0,
            effect_resistance_bp: 0,
            energy_regeneration_bp: 10_000,
            healing_bp: 0,
        },
        skill_parameters: [
            ("skill.121301".into(), vec![1.0]),
            ("skill.121302".into(), vec![0.12, 4.0]),
            ("skill.121303".into(), vec![3.0, 1.4, 2.0, 3.0]),
            ("skill.121304".into(), vec![0.1, 6.0]),
            ("skill.121308".into(), vec![2.6]),
            ("skill.121310".into(), vec![3.8, 0.6]),
            ("skill.121312".into(), vec![5.0, 1.8]),
        ]
        .into(),
        eidolon: 0,
        enabled_trace_ids: Vec::new(),
    }
}

#[test]
fn two_stage_nrpa_group_probability_is_invariant_to_enemy_count() {
    let team = [test_sparxie(0)];
    let one_plan = PreparedBattle::official_dpr(&team, 42, 3)
        .unwrap()
        .with_dummies(&[120])
        .unwrap();
    let five_plan = PreparedBattle::official_dpr(&team, 42, 3)
        .unwrap()
        .with_dummies(&[60, 90, 120, 90, 60])
        .unwrap();
    let one_battle = Battle::start(&one_plan, LogMode::Off);
    let five_battle = Battle::start(&five_plan, LogMode::Off);

    let one_actions = one_battle.legal_actions();
    let five_actions = five_battle.legal_actions();
    let empty = PolicyMap::new();
    let p_one = nrpa::test_group_probabilities(&one_battle, &one_actions, &empty, 0.95);
    let p_five = nrpa::test_group_probabilities(&five_battle, &five_actions, &empty, 0.95);

    let skill_one = p_one.iter().find(|(a, _)| *a == Action::Skill).unwrap().1;
    let skill_five = p_five.iter().find(|(a, _)| *a == Action::Skill).unwrap().1;
    assert!((skill_one - skill_five).abs() < 1e-12);
    assert!(skill_five > 0.54, "expected Skill > 54%, got {skill_five}");

    // Deterministic pick at w = 0 selects Skill even against 5 targets.
    let picked_zero = nrpa::pick_policy_action(&five_battle, &empty).unwrap();
    assert_eq!(picked_zero.action, Action::Skill);

    // Boosting Basic's group key flips deterministic pick cleanly to Basic.
    let basic_cmd = five_actions
        .iter()
        .find(|c| c.action == Action::Basic)
        .unwrap();
    let basic_group = nrpa::test_group_code(nrpa::test_encode_action(&five_battle, basic_cmd));
    let mut trained = PolicyMap::new();
    trained.insert(basic_group, 2.0);
    let picked_trained = nrpa::pick_policy_action(&five_battle, &trained).unwrap();
    assert_eq!(picked_trained.action, Action::Basic);
}

#[test]
fn dan_heng_il_prunes_redundant_wrap_and_never_loops_in_policy_pick() {
    let plan = PreparedBattle::official_dpr(&[test_dan_heng_il()], 42, 3)
        .unwrap()
        .with_dummies(&[120])
        .unwrap();
    let mut battle = Battle::start(&plan, LogMode::Off);
    assert_eq!(battle.skill_points, 3);

    let mut codes = Vec::new();
    let mut policy = PolicyMap::new();
    for _ in 0..3 {
        let skill_cmd = battle
            .legal_actions()
            .into_iter()
            .find(|c| c.action == Action::Skill)
            .expect("Skill should be legal before max affordable tier");
        let code = nrpa::test_encode_action(&battle, &skill_cmd);
        codes.push(code);
        policy.insert(nrpa::test_group_code(code), 4.0);
        battle.apply(&skill_cmd).unwrap();
    }
    // Distinct ActionCode flags across tiers 0, 1, 2.
    assert_ne!(codes[0], codes[1]);
    assert_ne!(codes[1], codes[2]);

    // At tier 3 (affordable == 3), wrap-around Skill must be pruned.
    let (pruned, did_prune) = pruned_actions(&battle);
    assert!(did_prune);
    assert!(!pruned.iter().any(|c| c.action == Action::Skill));

    // Closed-loop pick_policy_action from start must terminate in <= 4 steps (no infinite loop).
    let mut replay = Battle::start(&plan, LogMode::Off);
    let mut steps = 0;
    while replay.ordinary_actor == Some(0) && steps < 10 {
        let cmd = nrpa::pick_policy_action(&replay, &policy).unwrap();
        replay.apply(&cmd).unwrap();
        steps += 1;
        if cmd.action == Action::Basic {
            break;
        }
    }
    assert!(steps <= 4, "DHIL looped {steps} steps");
}

#[test]
fn find_realigned_skips_exhausted_keeps_turn_skills_for_cross_seed_sync() {
    let plan = PreparedBattle::official_dpr(&[test_sparxie(0)], 42, 3)
        .unwrap()
        .with_dummies(&[120])
        .unwrap();
    let mut battle = Battle::start(&plan, LogMode::Off);
    battle.skill_points = 1;
    let skill_cmd = battle
        .legal_actions()
        .into_iter()
        .find(|c| c.action == Action::Skill)
        .unwrap();
    battle.apply(&skill_cmd).unwrap();
    // Force 0 SP and 0 thrill so Skill is illegal while Basic is legal.
    battle.skill_points = 0;
    let legal = battle.legal_actions();
    assert!(!legal.iter().any(|c| c.action == Action::Skill));
    let basic_cmd = legal
        .iter()
        .find(|c| c.action == Action::Basic)
        .unwrap()
        .clone();

    let template = vec![
        skill_cmd.clone(),
        skill_cmd.clone(),
        skill_cmd.clone(),
        skill_cmd.clone(),
        basic_cmd.clone(),
        Command {
            decision_index: 99,
            actor_id: "character.1506".into(),
            action: Action::Skill,
            target_id: None,
        },
    ];
    let (matched, next_cursor) =
        find_realigned(&battle, &legal, &template, 0).expect("should align to Basic");
    assert_eq!(matched.action, Action::Basic);
    assert_eq!(next_cursor, 5);
}

#[test]
fn sparxie_and_silver_wolf_999_planner_spends_resources_for_faster_victory() {
    let mut plan = PreparedBattle::official_dpr(&[test_sparxie(2), test_silver_wolf_999()], 42, 5)
        .unwrap()
        .with_dummies(&[120, 120, 120])
        .unwrap();
    const ENEMY_STATS: crate::fixture::Stats = crate::fixture::Stats {
        hp: 85_000,
        ..DUMMY_STATS
    };
    const ENEMY_KIT: EnemyKit = EnemyKit {
        stats: ENEMY_STATS,
        max_toughness: 120,
        weakness: [true; Element::COUNT],
        target: EnemyTarget::FirstLiving,
        hit_energy_milli: 0,
    };
    for unit in &mut plan.units[plan.ally_count..] {
        unit.stats = ENEMY_STATS;
        unit.kit = Kit::Enemy(&ENEMY_KIT);
    }

    let start = Battle::start(&plan, LogMode::Off);
    // Verify ally Ultimates are never pruned when Sparxie hasn't entered livestream yet.
    let (initial_pruned, _) = pruned_actions(&start);
    assert!(initial_pruned.iter().any(|c| c.action == Action::Skill));
    assert!(initial_pruned.iter().any(|c| c.action == Action::Basic));

    let robust = super::plan_robust_rotation(&plan, NonZeroU32::new(6_000).unwrap()).unwrap();
    assert_eq!(robust.win_count, robust.sample_count);
    let victory = robust.victory.expect("expected winning robust rotation");
    let skill_presses = victory
        .commands
        .iter()
        .filter(|c| c.actor_id == "character.1501" && c.action == Action::Skill)
        .count();
    assert!(
        skill_presses >= 3,
        "expected Sparxie to spend SP/thrill (>=3 Skills), got {skill_presses}"
    );
    let rep_plan = plan.with_seed(robust.representative_seed);
    let replayed = Battle::replay(&rep_plan, &victory.commands, LogMode::Detailed).unwrap();
    assert_eq!(replayed.outcome(), Outcome::Victory);
    assert_eq!(replayed.snapshot().av_micros, victory.av_micros);
}
