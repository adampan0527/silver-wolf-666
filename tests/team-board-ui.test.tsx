/**
 * @vitest-environment happy-dom
 * Component tests for pointer drag-to-swap reordering in TeamBoard.
 */
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { TeamBoard } from '../src/team/TeamBoard';
import type { CharacterSummary, TeamSlots } from '../src/training/client';

vi.mock('../src/characters/CharacterCard', () => ({
  CharacterCardBody: ({ character }: { character?: CharacterSummary }) => (
    <span>{character?.name ?? '空位'}</span>
  ),
  CharacterStatGrid: () => null,
}));

vi.mock('../src/team/CharacterPicker', () => ({
  CharacterPicker: ({ index }: { index: number }) => (
    <div role="dialog" data-testid="character-picker">
      站位 {index + 1}
    </div>
  ),
}));

afterEach(cleanup);

function makeCharacter(id: string, name: string): CharacterSummary {
  return {
    id,
    name,
    element: 'Quantum',
    path: 'Nihility',
    source_ids: [id],
    stats: {
      hp: null,
      attack: null,
      defense: null,
      speed: null,
      crit_rate: null,
      crit_damage: null,
      element_damage: null,
      break_effect: null,
      elation: null,
      healing_boost: null,
      energy_regeneration: null,
      effect_hit_rate: null,
      effect_resistance: null,
    },
  };
}

const roster: CharacterSummary[] = [
  makeCharacter('char.1', '银狼'),
  makeCharacter('char.2', '流萤'),
  makeCharacter('char.3', '阮·梅'),
];

function mockSlotRects(buttons: HTMLButtonElement[]) {
  buttons.forEach((button, index) => {
    const left = index * 110;
    const right = left + 100;
    button.getBoundingClientRect = () =>
      ({
        x: left,
        y: 0,
        left,
        right,
        top: 0,
        bottom: 160,
        width: 100,
        height: 160,
        toJSON: () => ({}),
      }) as DOMRect;
  });
}

function getSlotButtons(): HTMLButtonElement[] {
  return [
    screen.getByRole('button', { name: /^站位 1：/ }),
    screen.getByRole('button', { name: /^站位 2：/ }),
    screen.getByRole('button', { name: /^站位 3：/ }),
    screen.getByRole('button', { name: /^站位 4：/ }),
  ] as HTMLButtonElement[];
}

describe('TeamBoard drag-to-swap', () => {
  test('swaps two occupied slots when dragged across and suppresses post-drag click', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', 'char.2', 'char.3', null];
    const { container } = render(
      <TeamBoard roster={roster} slots={slots} onChange={onChange} />,
    );
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[0], {
      pointerId: 1,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 1,
      clientX: 250,
      clientY: 60,
    });

    expect(buttons[0].dataset.dragging).toBe('true');
    expect(buttons[2].dataset.dropTarget).toBe('true');
    expect(container.querySelector('.ally-drag-ghost')?.textContent).toContain(
      '银狼',
    );
    expect(container.querySelector('.ally-drag-ghost')?.textContent).toContain(
      '→ 站位 3',
    );

    fireEvent.pointerUp(window, {
      pointerId: 1,
      clientX: 250,
      clientY: 60,
    });
    fireEvent.click(buttons[0]);

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith(['char.3', 'char.2', 'char.1', null]);
    expect(screen.queryByTestId('character-picker')).toBeNull();
  });

  test('moves occupied slot into an empty slot', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', 'char.2', 'char.3', null];
    render(<TeamBoard roster={roster} slots={slots} onChange={onChange} />);
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[0], {
      pointerId: 2,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 2,
      clientX: 360,
      clientY: 60,
    });
    fireEvent.pointerUp(window, {
      pointerId: 2,
      clientX: 360,
      clientY: 60,
    });
    fireEvent.click(buttons[0]);

    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith([null, 'char.2', 'char.3', 'char.1']);
    expect(screen.queryByTestId('character-picker')).toBeNull();
  });

  test('does not swap when released outside all slots or back on source slot', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', 'char.2', null, null];
    render(<TeamBoard roster={roster} slots={slots} onChange={onChange} />);
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[0], {
      pointerId: 3,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 3,
      clientX: 40,
      clientY: 260,
    });
    fireEvent.pointerUp(window, {
      pointerId: 3,
      clientX: 40,
      clientY: 260,
    });
    fireEvent.click(buttons[0]);

    fireEvent.pointerDown(buttons[0], {
      pointerId: 4,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 4,
      clientX: 150,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 4,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerUp(window, {
      pointerId: 4,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.click(buttons[0]);

    expect(onChange).not.toHaveBeenCalled();
    expect(screen.queryByTestId('character-picker')).toBeNull();
  });

  test('cancels active drag when Escape is pressed', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', 'char.2', null, null];
    render(<TeamBoard roster={roster} slots={slots} onChange={onChange} />);
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[0], {
      pointerId: 5,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 5,
      clientX: 150,
      clientY: 60,
    });
    expect(buttons[0].dataset.dragging).toBe('true');

    fireEvent.keyDown(window, { key: 'Escape' });
    expect(buttons[0].dataset.dragging).toBeUndefined();

    fireEvent.pointerUp(window, {
      pointerId: 5,
      clientX: 150,
      clientY: 60,
    });
    expect(onChange).not.toHaveBeenCalled();
  });

  test('still opens CharacterPicker on short click below drag threshold', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', 'char.2', null, null];
    render(<TeamBoard roster={roster} slots={slots} onChange={onChange} />);
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[1], {
      pointerId: 6,
      button: 0,
      clientX: 140,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 6,
      clientX: 142,
      clientY: 61,
    });
    fireEvent.pointerUp(window, {
      pointerId: 6,
      clientX: 142,
      clientY: 61,
    });
    fireEvent.click(buttons[1]);

    expect(onChange).not.toHaveBeenCalled();
    expect(screen.getByTestId('character-picker').textContent).toContain(
      '站位 2',
    );
  });

  test('ignores drag on empty slots and when disabled', () => {
    const onChange = vi.fn();
    const slots: TeamSlots = ['char.1', null, null, null];
    const { rerender } = render(
      <TeamBoard roster={roster} slots={slots} onChange={onChange} />,
    );
    const buttons = getSlotButtons();
    mockSlotRects(buttons);

    fireEvent.pointerDown(buttons[1], {
      pointerId: 7,
      button: 0,
      clientX: 140,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 7,
      clientX: 40,
      clientY: 60,
    });
    expect(buttons[1].dataset.dragging).toBeUndefined();
    fireEvent.pointerUp(window, {
      pointerId: 7,
      clientX: 40,
      clientY: 60,
    });

    rerender(
      <TeamBoard roster={roster} slots={slots} onChange={onChange} disabled />,
    );
    const disabledButtons = getSlotButtons();
    mockSlotRects(disabledButtons);
    fireEvent.pointerDown(disabledButtons[0], {
      pointerId: 8,
      button: 0,
      clientX: 40,
      clientY: 60,
    });
    fireEvent.pointerMove(window, {
      pointerId: 8,
      clientX: 150,
      clientY: 60,
    });
    expect(disabledButtons[0].dataset.dragging).toBeUndefined();
    fireEvent.pointerUp(window, {
      pointerId: 8,
      clientX: 150,
      clientY: 60,
    });

    expect(onChange).not.toHaveBeenCalled();
  });
});
