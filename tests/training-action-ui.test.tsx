/**
 * @vitest-environment happy-dom
 * Component tests verifying enhanced action labels and wiring across training panels.
 */
import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { BattlePanel } from '../src/training/Battle';
import { DprResults } from '../src/training/Dpr';
import { PlannedBattle } from '../src/training/PlannedBattle';
import { Timeline } from '../src/training/Timeline';
import type {
  BattleEvent,
  BattleSnapshot,
  BattleView,
  Command,
  DprResult,
  Name,
  PlannedReplay,
} from '../src/training/client';

vi.mock('../src/characters/CharacterCard', () => ({
  CharacterPortrait: ({ name }: { name: string }) => <span>{name}</span>,
}));
vi.mock('../src/team/EnemyArt', () => ({
  EnemyAvatar: ({ file }: { file: string }) => <span>{file}</span>,
}));

afterEach(cleanup);

const baseSnapshot: BattleSnapshot = {
  outcome: 'ongoing',
  av_micros: 0,
  wave_index: 0,
  decision_index: 0,
  ordinary_actor_id: 'firefly',
  skill_points: 3,
  skill_point_cap: 5,
  enemy_hp_lost: 0,
  units: [
    {
      unit_id: 'firefly',
      is_ally: true,
      hp: 3000,
      max_hp: 3000,
      energy_milli: 120_000,
      max_energy_milli: 240_000,
      toughness: 0,
      max_toughness: 0,
      speed_micros: 150_000_000,
    },
    {
      unit_id: 'enemy.1',
      is_ally: false,
      hp: 10_000,
      max_hp: 10_000,
      energy_milli: 0,
      max_energy_milli: 0,
      toughness: 120,
      max_toughness: 120,
      speed_micros: 100_000_000,
    },
  ],
};

function makeBattleView(names: Name[], events: BattleEvent[] = []): BattleView {
  return { id: 1, snapshot: baseSnapshot, order: [], events, names };
}

describe('BattlePanel enhanced action labels', () => {
  test('renders Firefly enhanced basic and skill without plain skill and emits clicked command', async () => {
    const user = userEvent.setup();
    const onCommand = vi.fn();
    const legalActions: Command[] = [
      {
        decision_index: 0,
        actor_id: 'firefly',
        action: 'basic',
        target_id: 'enemy.1',
      },
      {
        decision_index: 0,
        actor_id: 'firefly',
        action: 'skill',
        target_id: 'enemy.1',
      },
    ];
    render(
      <BattlePanel
        battle={makeBattleView([
          { id: 'firefly', name: '流萤', character_id: 'character.1310' },
          { id: 'enemy.1', name: '靶机 1' },
        ])}
        legalActions={legalActions}
        enhancedLegalActions={[true, true]}
        onCommand={onCommand}
      />,
    );

    expect(
      screen.getByRole('button', { name: '强化普攻 → 靶机 1' }),
    ).toBeTruthy();
    const enhancedSkill = screen.getByRole('button', {
      name: '强化战技 → 靶机 1',
    });
    expect(screen.queryByRole('button', { name: '战技 → 靶机 1' })).toBeNull();
    await user.click(enhancedSkill);
    expect(onCommand).toHaveBeenCalledWith(legalActions[1]);
  });

  test('distinguishes Phainon enhanced skills and keeps Sparkle skill ordinary', () => {
    const legalActions: Command[] = [
      {
        decision_index: 0,
        actor_id: 'phainon',
        action: 'skill',
        target_id: null,
      },
      {
        decision_index: 0,
        actor_id: 'phainon',
        action: 'enhanced_skill',
        target_id: null,
      },
      {
        decision_index: 0,
        actor_id: 'sparkle',
        action: 'skill',
        target_id: 'phainon',
      },
    ];
    render(
      <BattlePanel
        battle={makeBattleView([
          { id: 'phainon', name: '白厄', character_id: 'character.1408' },
          { id: 'sparkle', name: '花火', character_id: 'character.1306' },
        ])}
        legalActions={legalActions}
        enhancedLegalActions={[true, false, false]}
        onCommand={vi.fn()}
      />,
    );

    expect(screen.getByRole('button', { name: '强化战技·灾厄' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '强化战技·支柱' })).toBeTruthy();
    expect(screen.getByRole('button', { name: '战技 → 白厄' })).toBeTruthy();
    expect(
      screen.queryByRole('button', { name: /强化战技 → 白厄/ }),
    ).toBeNull();
  });
});

describe('Timeline enhanced action events', () => {
  test('includes enhanced_action in key events and updates detail pane when selected', async () => {
    const user = userEvent.setup();
    const events: BattleEvent[] = [
      {
        av_micros: 10_000_000,
        wave_index: 0,
        source_id: 'character.1310',
        target_id: 'enemy.1',
        kind: { event: 'enhanced_action', detail: 'skill' },
      },
      {
        av_micros: 20_000_000,
        wave_index: 0,
        source_id: 'character.1310',
        target_id: 'enemy.1',
        kind: { event: 'action', detail: 'basic' },
      },
    ];
    const names = new Map([
      ['character.1310', '流萤'],
      ['enemy.1', '靶机 1'],
    ]);
    render(<Timeline events={events} unitName={(id) => names.get(id) ?? id} />);

    const select = screen.getByLabelText('定位事件') as HTMLSelectElement;
    expect(select.options).toHaveLength(2);
    expect(select.options[0].textContent).toContain('强化战技');
    await user.selectOptions(select, '0');
    const status = screen.getByRole('status');
    expect(within(status).getByText('强化战技')).toBeTruthy();
  });
});

describe('DprResults enhanced hit labels', () => {
  test('opens hit breakdown and distinguishes enhanced vs ordinary hits', async () => {
    const user = userEvent.setup();
    const result: DprResult = {
      cycles: 3,
      total_damage: 3000,
      dpr: 1000,
      characters: [
        {
          unit_id: 'character.1310',
          own_damage: 3000,
          assist_damage: 0,
          dpr: 1000,
        },
      ],
      targets: [
        {
          max_toughness: 120,
          damage: 3000,
          hits: [
            {
              av_micros: 0,
              source_id: 'character.1310',
              action: 'skill',
              enhanced: false,
              kind: 'direct',
              critical: false,
              amount: 1000,
              credits: [{ unit_id: 'character.1310', amount: 1000 }],
            },
            {
              av_micros: 10_000_000,
              source_id: 'character.1310',
              action: 'skill',
              enhanced: true,
              kind: 'direct',
              critical: true,
              amount: 2000,
              credits: [{ unit_id: 'character.1310', amount: 2000 }],
            },
          ],
        },
      ],
    };
    render(
      <DprResults
        result={result}
        unitName={(id) => (id === 'character.1310' ? '流萤' : id)}
      />,
    );

    await user.click(screen.getByText(/靶机 1/));
    const list = screen.getByRole('list', { name: '靶机 1 伤害明细' });
    const items = within(list).getAllByRole('listitem');
    expect(items[0].textContent).toContain('· 战技 ·');
    expect(items[1].textContent).toContain('· 强化战技 ·');
  });
});

describe('PlannedBattle enhanced step wiring', () => {
  test('propagates enhanced_action events into order list and settlement log', async () => {
    const user = userEvent.setup();
    const commands: Command[] = [
      {
        decision_index: 0,
        actor_id: 'character.1310',
        action: 'skill',
        target_id: 'enemy.1',
      },
    ];
    const replay: PlannedReplay = {
      frames: [
        {
          snapshot: { ...baseSnapshot, ordinary_actor_id: 'character.1310' },
          event_count: 0,
        },
        {
          snapshot: {
            ...baseSnapshot,
            av_micros: 10_000_000,
            decision_index: 1,
          },
          event_count: 1,
        },
      ],
      events: [
        {
          av_micros: 0,
          wave_index: 0,
          source_id: 'character.1310',
          target_id: 'enemy.1',
          kind: { event: 'enhanced_action', detail: 'skill' },
        },
      ],
    };
    render(
      <PlannedBattle
        commands={commands}
        replay={replay}
        names={[
          {
            id: 'character.1310',
            name: '流萤',
            character_id: 'character.1310',
          },
          { id: 'enemy.1', name: '靶机 1' },
        ]}
        profiles={[]}
      />,
    );

    const order = screen.getByRole('complementary', { name: '行动轴顺序' });
    expect(
      within(order).getByRole('button', { name: /强化战技/ }),
    ).toBeTruthy();
    await user.click(screen.getByRole('button', { name: '下一步' }));
    expect(screen.getByText('已执行 1 / 1 步')).toBeTruthy();
    await user.click(screen.getByText('结算记录'));
    const status = screen.getByRole('status');
    expect(within(status).getByText('强化战技 · 流萤 → 靶机 1')).toBeTruthy();
    const log = screen.getByText('结算记录').closest('details');
    expect(log).not.toBeNull();
    expect(within(log!).getByText('强化战技 · 流萤 → 靶机 1')).toBeTruthy();
  });
});
