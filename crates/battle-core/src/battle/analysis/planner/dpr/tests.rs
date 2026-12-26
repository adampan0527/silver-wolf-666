//! Unit tests for multi-seed robust DPR rotation planning and fast dummy accumulation.

use std::num::NonZeroU32;

use super::{DprSearchOptions, plan_robust_dpr_rotation, plan_robust_dpr_rotation_with_options};
use crate::{
    Battle, CombatPath, CombatType, LogMode, OfficialCharacter, OfficialStats, PreparedBattle,
    STANDARD_DPR_SCENARIO, Session,
    battle::analysis::{AV_MICROS, collect_dpr_replay},
    calculate_dpr,
    fixture::Element,
};

const EXAMPLE_SESSION: &str =
    include_str!("../../../../../../../contracts/battle-session.v1.example.json");

fn base_stats(speed_micros: u64, crit_rate_bp: u32, crit_damage_bp: u32) -> OfficialStats {
    OfficialStats {
        hp: 3_500,
        base_hp: 1_200,
        attack: 2_800,
        base_attack: 1_200,
        defense: 1_100,
        base_defense: 500,
        base_aggro: 100,
        base_speed_micros: speed_micros,
        speed_micros,
        crit_rate_bp,
        crit_damage_bp,
        element_damage_bp: [0; Element::COUNT],
        elation_bp: 0,
        break_effect_bp: 0,
        effect_hit_rate_bp: 0,
        effect_resistance_bp: 0,
        energy_regeneration_bp: 10_000,
        healing_bp: 0,
    }
}

fn seele_e6() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1102".into(),
        form_id: "character.1102".into(),
        combat_type: CombatType {
            path: CombatPath::Hunt,
            element: Element::Quantum,
        },
        energy_capacity: 120,
        level: 80,
        stats: base_stats(135_000_000, 7_500, 15_000),
        skill_parameters: [
            ("skill.110201".into(), vec![1.0]),
            ("skill.110202".into(), vec![2.2, 0.25, 2.0]),
            ("skill.110203".into(), vec![4.25]),
            ("skill.110204".into(), vec![0.8, 1.0]),
        ]
        .into(),
        eidolon: 6,
        enabled_trace_ids: Vec::new(),
    }
}

fn bronya_e0() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1101".into(),
        form_id: "character.1101".into(),
        combat_type: CombatType {
            path: CombatPath::Harmony,
            element: Element::Wind,
        },
        energy_capacity: 120,
        level: 80,
        stats: base_stats(134_000_000, 500, 18_000),
        skill_parameters: [
            ("skill.110101".into(), vec![1.0]),
            ("skill.110102".into(), vec![0.66, 0.0, 1.0, 1.0]),
            ("skill.110103".into(), vec![0.55, 0.16, 0.2, 2.0]),
            ("skill.110104".into(), vec![0.3]),
        ]
        .into(),
        eidolon: 0,
        enabled_trace_ids: Vec::new(),
    }
}

fn dan_heng_il_e0() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "character.1213".into(),
        form_id: "character.1213".into(),
        combat_type: CombatType {
            path: CombatPath::Destruction,
            element: Element::Imaginary,
        },
        energy_capacity: 140,
        level: 80,
        stats: base_stats(136_000_000, 7_500, 14_000),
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
fn fast_dummy_total_matches_full_attributed_replay_bit_for_bit() {
    // Seele E6 triggers capture_ultimate_damage + true_damage; Bronya adds buff assists.
    let team = vec![seele_e6(), bronya_e0()];
    let plan = PreparedBattle::official_dpr(&team, 101, 3).unwrap();
    let toughness = &[30, 120, 30];
    let cycles = STANDARD_DPR_SCENARIO.cycles;
    let search =
        plan_robust_dpr_rotation(&plan, toughness, cycles, NonZeroU32::new(600).unwrap()).unwrap();

    let end_av = (150 + 100 * (u64::from(cycles.get()) - 1)) * AV_MICROS;
    let dummy_plan = plan
        .with_dummies(toughness)
        .unwrap()
        .with_seed(search.representative_seed);
    let mut fast = Battle::start_dummy_fast(&dummy_plan, end_av);
    for cmd in &search.commands {
        if fast.av_micros >= end_av {
            break;
        }
        fast.apply(cmd).unwrap();
    }
    let full = collect_dpr_replay(
        &plan.with_seed(search.representative_seed),
        toughness,
        cycles,
        &search.commands,
    )
    .unwrap();
    assert_eq!(fast.dummy_damage_total(), full.total_damage);
    assert_eq!(full.total_damage, search.result.total_damage);
    assert!(full.total_damage > 0);
}

#[test]
fn robust_dpr_is_seed_independent_deterministic_and_thread_invariant() {
    let session = Session::from_json(EXAMPLE_SESSION).unwrap();
    let mut input_a = session.input.clone();
    input_a.seed = 11;
    let mut input_b = session.input;
    input_b.seed = 9_999;
    let plan_a = PreparedBattle::new(&input_a).unwrap();
    let plan_b = PreparedBattle::new(&input_b).unwrap();
    let toughness = &[30, 120, 30];
    let cycles = STANDARD_DPR_SCENARIO.cycles;
    let budget = NonZeroU32::new(1_500).unwrap();

    let multi_a = plan_robust_dpr_rotation(&plan_a, toughness, cycles, budget).unwrap();
    let multi_b = plan_robust_dpr_rotation(&plan_b, toughness, cycles, budget).unwrap();
    let single_thread = plan_robust_dpr_rotation_with_options(
        &plan_a,
        toughness,
        cycles,
        DprSearchOptions {
            budget,
            max_threads: Some(1),
            seed_template: None,
            seed_policy: None,
        },
    )
    .unwrap();

    assert_eq!(multi_a, multi_b);
    assert_eq!(multi_a, single_thread);
    assert!(multi_a.evaluated <= budget.get());
    assert_eq!(multi_a.sample_count, 3);
    assert_eq!(
        multi_a.result.total_damage,
        multi_a
            .result
            .characters
            .iter()
            .map(|c| c.own_damage + c.assist_damage)
            .sum::<u64>()
    );
    assert_eq!(
        multi_a.result.total_damage,
        multi_a.result.targets.iter().map(|t| t.damage).sum::<u64>()
    );

    let replay_plan = plan_a
        .with_dummies(toughness)
        .unwrap()
        .with_seed(multi_a.representative_seed);
    let replayed = Battle::replay(&replay_plan, &multi_a.commands, LogMode::Detailed).unwrap();
    assert!(!replayed.events().is_empty());
}

#[test]
fn robust_dpr_matches_or_beats_fixed_dpr_and_supports_seed_template() {
    let team = vec![dan_heng_il_e0(), bronya_e0()];
    let plan = PreparedBattle::official_dpr(&team, 101, 3).unwrap();
    let toughness = &[30, 120, 30];
    let cycles = STANDARD_DPR_SCENARIO.cycles;

    let fixed_101 = calculate_dpr(&plan.with_seed(101), toughness, cycles).unwrap();
    let planned_single =
        plan_robust_dpr_rotation(&plan, toughness, cycles, NonZeroU32::new(800).unwrap()).unwrap();
    assert_eq!(planned_single.sample_count, 1);
    assert!(
        planned_single.mean_total_damage >= fixed_101.total_damage,
        "planned {} should be >= fixed {}",
        planned_single.mean_total_damage,
        fixed_101.total_damage
    );

    let seeded = plan_robust_dpr_rotation_with_options(
        &plan,
        toughness,
        cycles,
        DprSearchOptions {
            budget: NonZeroU32::new(800).unwrap(),
            max_threads: Some(1),
            seed_template: Some(&planned_single.commands),
            seed_policy: Some(&planned_single.learned_policy),
        },
    )
    .unwrap();
    assert!(seeded.mean_total_damage >= planned_single.mean_total_damage);
}
