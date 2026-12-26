use crate::{
    Action, Battle, CombatPath, CombatType, Element, LogMode, OfficialCharacter, OfficialEnemy,
    OfficialStats, PreparedBattle,
};

fn test_ally() -> OfficialCharacter {
    OfficialCharacter {
        unit_id: "ally.a1".into(),
        form_id: "character.1008".into(),
        combat_type: CombatType {
            path: CombatPath::Destruction,
            element: Element::Thunder,
        },
        energy_capacity: 110,
        level: 80,
        stats: OfficialStats {
            hp: 80_000,
            base_hp: 80_000,
            attack: 1_200,
            base_attack: 1_200,
            defense: 1_000,
            base_defense: 1_000,
            base_aggro: 125,
            base_speed_micros: 120_000_000,
            speed_micros: 120_000_000,
            crit_rate_bp: 0,
            crit_damage_bp: 5_000,
            element_damage_bp: [0; Element::COUNT],
            break_effect_bp: 0,
            elation_bp: 0,
            effect_hit_rate_bp: 0,
            energy_regeneration_bp: 10_000,
            healing_bp: 0,
            effect_resistance_bp: 0,
        },
        skill_parameters: [
            ("skill.100801".into(), vec![1.0]),
            ("skill.100802".into(), vec![0.15, 2.4]),
            ("skill.100803".into(), vec![3.2, 1.6]),
            ("skill.100804".into(), vec![0.36]),
        ]
        .into(),
        eidolon: 0,
        enabled_trace_ids: Vec::new(),
    }
}

#[test]
fn nikador_glory_counts_enhanced_skill_and_enhanced_ultimate() {
    let plan = PreparedBattle::official_encounter(
        &[test_ally()],
        &[vec![OfficialEnemy {
            unit_id: "enemy.nikador".into(),
            enemy_id: "4014010".into(),
            level: 80,
        }]],
        19,
        5,
    )
    .expect("valid nikador encounter");
    let mut battle = Battle::start(&plan, LogMode::Detailed);
    battle.units[0].nikador_glory_stacks = 1;

    battle.on_nikador_ally_action(0, Action::Basic);
    assert_eq!(battle.units[0].nikador_glory_stacks, 1);

    battle.on_nikador_ally_action(0, Action::EnhancedSkill);
    assert_eq!(battle.units[0].nikador_glory_stacks, 2);

    battle.units[0].nikador_glory_stacks = 1;
    battle.on_nikador_ally_action(0, Action::EnhancedUltimate);
    assert_eq!(battle.units[0].nikador_glory_stacks, 2);
}
