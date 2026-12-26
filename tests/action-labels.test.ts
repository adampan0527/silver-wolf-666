/** Tests for enhanced action label formatting and planned command grouping. */
import { describe, expect, test } from 'vitest';
import type {
  BattleEvent,
  Command,
  Name,
  PlannedReplay,
} from '../src/training/client';
import { groupPlannedCommands } from '../src/training/plannedSteps';
import { actionName, eventTitle } from '../src/training/timelineFormat';

function makeEvent(
  event: 'action' | 'enhanced_action',
  action: Command['action'],
  sourceId: string,
  avMicros = 0,
): BattleEvent {
  return {
    av_micros: avMicros,
    wave_index: 0,
    source_id: sourceId,
    target_id: null,
    kind: { event, detail: action },
  };
}

function makeFrame(
  avMicros: number,
  eventCount: number,
): PlannedReplay['frames'][number] {
  return {
    snapshot: {
      outcome: 'ongoing',
      av_micros: avMicros,
      wave_index: 0,
      decision_index: 0,
      ordinary_actor_id: 'character.1310',
      skill_points: 3,
      enemy_hp_lost: 0,
      units: [],
    },
    event_count: eventCount,
  };
}

describe('actionName', () => {
  test('distinguishes ordinary and enhanced basic, skill, and ultimate labels', () => {
    expect(actionName('basic', 'character.1310', false)).toBe('普攻');
    expect(actionName('basic', 'character.1310', true)).toBe('强化普攻');
    expect(actionName('skill', 'character.1310', false)).toBe('战技');
    expect(actionName('skill', 'character.1310', true)).toBe('强化战技');
    expect(actionName('ultimate', 'character.1310', false)).toBe('终结技');
    expect(actionName('ultimate', 'character.1310', true)).toBe('强化终结技');
    expect(actionName('enhanced_skill', 'character.1508', false)).toBe(
      '强化战技',
    );
    expect(actionName('enhanced_ultimate', 'character.1302', false)).toBe(
      '强化终结技',
    );
  });

  test('applies character-specific labels for Phainon, Archer, Sparkle, and Yukong', () => {
    expect(actionName('skill', 'character.1408', true)).toBe('强化战技·灾厄');
    expect(actionName('enhanced_skill', 'character.1408', false)).toBe(
      '强化战技·支柱',
    );
    expect(actionName('enhanced_skill', 'character.1015', false)).toBe(
      '结束回路连接',
    );
    expect(actionName('skill', 'character.1306', false)).toBe('战技');
    expect(actionName('basic', 'character.1207', false)).toBe('普攻');
  });
});

describe('eventTitle', () => {
  test('renders enhanced action events separately from ordinary actions', () => {
    expect(eventTitle(makeEvent('action', 'skill', 'character.1310'))).toBe(
      '战技',
    );
    expect(
      eventTitle(makeEvent('enhanced_action', 'skill', 'character.1310')),
    ).toBe('强化战技');
    expect(
      eventTitle(makeEvent('enhanced_action', 'basic', 'character.1310')),
    ).toBe('强化普攻');
    expect(
      eventTitle(makeEvent('enhanced_action', 'skill', 'character.1408')),
    ).toBe('强化战技·灾厄');
  });
});

describe('groupPlannedCommands', () => {
  test('preserves enhanced flags from the events in each command window', () => {
    const commands: Command[] = [
      {
        decision_index: 0,
        actor_id: 'character.1310',
        action: 'skill',
        target_id: 'enemy.1',
      },
      {
        decision_index: 1,
        actor_id: 'character.1310',
        action: 'skill',
        target_id: 'enemy.1',
      },
    ];
    const frames = [
      makeFrame(0, 0),
      makeFrame(100_000_000, 1),
      makeFrame(200_000_000, 2),
    ];
    const events: BattleEvent[] = [
      makeEvent('action', 'skill', 'character.1310', 0),
      makeEvent('enhanced_action', 'skill', 'character.1310', 100_000_000),
    ];
    const byId = new Map<string, Name>([
      [
        'character.1310',
        { id: 'character.1310', name: '流萤', character_id: 'character.1310' },
      ],
    ]);

    const groups = groupPlannedCommands(commands, frames, events, byId);
    expect(groups).toHaveLength(2);
    expect(groups[0].enhanced).toBe(false);
    expect(groups[1].enhanced).toBe(true);
  });
});
