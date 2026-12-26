/**
 * Renders the 4-slot ally team board with picker dialog and pointer drag-to-swap reordering.
 * Does not persist team drafts or run combat calculations.
 */
import { useEffect, useId, useRef, useState } from 'react';
import {
  CharacterCardBody,
  CharacterStatGrid,
} from '../characters/CharacterCard';
import type { CharacterSummary, TeamSlots } from '../training/client';
import { CharacterPicker } from './CharacterPicker';

const DRAG_THRESHOLD_PX = 6;

type DragState = {
  pointerId: number;
  from: number;
  startX: number;
  startY: number;
  x: number;
  y: number;
  active: boolean;
  over: number | null;
};

function swapTeamSlots(slots: TeamSlots, from: number, to: number): TeamSlots {
  const next: TeamSlots = [...slots];
  [next[from], next[to]] = [next[to], next[from]];
  return next;
}

function findSlotAtPoint(
  slotElements: ReadonlyArray<HTMLElement | null>,
  x: number,
  y: number,
  fallbackTarget: EventTarget | null,
): number | null {
  let hasLayout = false;
  for (let index = 0; index < slotElements.length; index += 1) {
    const rect = slotElements[index]?.getBoundingClientRect();
    if (!rect || rect.width <= 0 || rect.height <= 0) continue;
    hasLayout = true;
    if (
      x >= rect.left &&
      x <= rect.right &&
      y >= rect.top &&
      y <= rect.bottom
    ) {
      return index;
    }
  }
  if (!hasLayout && fallbackTarget instanceof Element) {
    const slot = fallbackTarget.closest<HTMLElement>('[data-slot-index]');
    const raw = slot?.dataset.slotIndex;
    if (raw !== undefined) {
      const parsed = Number(raw);
      if (Number.isInteger(parsed)) return parsed;
    }
  }
  return null;
}

export function TeamBoard({
  roster,
  slots,
  onChange,
  disabled = false,
}: {
  roster: CharacterSummary[];
  slots: TeamSlots;
  onChange: (slots: TeamSlots) => void;
  disabled?: boolean;
}) {
  const [picking, setPicking] = useState<number>();
  const [drag, setDrag] = useState<DragState | null>(null);
  const dragRef = useRef<DragState | null>(null);
  const slotRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const suppressClickRef = useRef(false);
  const slotsRef = useRef(slots);
  const onChangeRef = useRef(onChange);
  slotsRef.current = slots;
  onChangeRef.current = onChange;

  const boardId = useId();
  const count = slots.filter((id) => id !== null).length;
  const tracking = drag !== null;
  const activeDrag = drag?.active ? drag : null;
  const draggedMember =
    activeDrag !== null
      ? roster.find((item) => item.id === slots[activeDrag.from])
      : undefined;

  useEffect(() => {
    if (disabled && dragRef.current) {
      dragRef.current = null;
      setDrag(null);
    }
  }, [disabled]);

  useEffect(() => {
    if (!tracking) return;

    function releaseClickSuppressionSoon() {
      window.setTimeout(() => {
        suppressClickRef.current = false;
      }, 0);
    }

    function handlePointerMove(event: PointerEvent) {
      const current = dragRef.current;
      if (!current || event.pointerId !== current.pointerId) return;
      const distance = Math.hypot(
        event.clientX - current.startX,
        event.clientY - current.startY,
      );
      if (!current.active && distance < DRAG_THRESHOLD_PX) return;

      if (!current.active) {
        suppressClickRef.current = true;
        try {
          slotRefs.current[current.from]?.setPointerCapture?.(
            current.pointerId,
          );
        } catch {
          // Synthetic pointer events in tests may not have an active pointerId.
        }
      }

      const over = findSlotAtPoint(
        slotRefs.current,
        event.clientX,
        event.clientY,
        event.target,
      );
      const next: DragState = {
        ...current,
        x: event.clientX,
        y: event.clientY,
        active: true,
        over,
      };
      dragRef.current = next;
      setDrag(next);
    }

    function handlePointerUp(event: PointerEvent) {
      const current = dragRef.current;
      if (!current || event.pointerId !== current.pointerId) return;
      dragRef.current = null;
      setDrag(null);

      if (!current.active) return;

      suppressClickRef.current = true;
      releaseClickSuppressionSoon();
      const target = findSlotAtPoint(
        slotRefs.current,
        event.clientX,
        event.clientY,
        event.target,
      );
      if (
        target !== null &&
        target !== current.from &&
        slotsRef.current[current.from] !== null
      ) {
        onChangeRef.current(
          swapTeamSlots(slotsRef.current, current.from, target),
        );
      }
    }

    function handlePointerCancel(event: PointerEvent) {
      const current = dragRef.current;
      if (!current || event.pointerId !== current.pointerId) return;
      if (current.active) releaseClickSuppressionSoon();
      dragRef.current = null;
      setDrag(null);
    }

    function handleBlur() {
      const current = dragRef.current;
      if (!current) return;
      if (current.active) releaseClickSuppressionSoon();
      dragRef.current = null;
      setDrag(null);
    }

    function handleKeyDown(event: KeyboardEvent) {
      if (event.key === 'Escape' && dragRef.current) {
        dragRef.current = null;
        setDrag(null);
        suppressClickRef.current = false;
      }
    }

    window.addEventListener('pointermove', handlePointerMove);
    window.addEventListener('pointerup', handlePointerUp);
    window.addEventListener('pointercancel', handlePointerCancel);
    window.addEventListener('blur', handleBlur);
    window.addEventListener('keydown', handleKeyDown);
    return () => {
      window.removeEventListener('pointermove', handlePointerMove);
      window.removeEventListener('pointerup', handlePointerUp);
      window.removeEventListener('pointercancel', handlePointerCancel);
      window.removeEventListener('blur', handleBlur);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [tracking]);

  return (
    <section className="field-zone" aria-labelledby={boardId}>
      <div className="section-heading">
        <div className="team-heading-group">
          <h3 id={boardId}>己方</h3>
          <span className="muted">拖动角色可对换站位</span>
        </div>
        <span className="tag numeric">{count} / 4</span>
      </div>
      <ol
        className="ally-slots"
        aria-label="己方站位"
        data-dragging={activeDrag ? 'true' : undefined}
      >
        {slots.map((id, position) => {
          const member = roster.find((item) => item.id === id);
          const statsId = `${boardId}-stats-${position}`;
          const isSource = activeDrag?.from === position;
          const isDropTarget =
            activeDrag !== null &&
            activeDrag.over === position &&
            activeDrag.from !== position;
          return (
            <li key={position}>
              <button
                ref={(node) => {
                  slotRefs.current[position] = node;
                }}
                type="button"
                className="choice ally-slot"
                data-slot-index={position}
                data-filled={member ? 'true' : undefined}
                data-dragging={isSource ? 'true' : undefined}
                data-drop-target={isDropTarget ? 'true' : undefined}
                title={member?.name}
                aria-label={`站位 ${position + 1}：${member?.name ?? '空位'}`}
                aria-describedby={
                  member ? `${statsId}-traits ${statsId}` : undefined
                }
                aria-haspopup="dialog"
                disabled={disabled}
                onDragStart={(event) => event.preventDefault()}
                onPointerDown={(event) => {
                  if (disabled || !member || event.button !== 0) return;
                  suppressClickRef.current = false;
                  const next: DragState = {
                    pointerId: event.pointerId,
                    from: position,
                    startX: event.clientX,
                    startY: event.clientY,
                    x: event.clientX,
                    y: event.clientY,
                    active: false,
                    over: position,
                  };
                  dragRef.current = next;
                  setDrag(next);
                }}
                onKeyDown={(event) => {
                  if (event.key === 'Enter' || event.key === ' ') {
                    suppressClickRef.current = false;
                  }
                }}
                onClick={() => {
                  if (suppressClickRef.current) {
                    suppressClickRef.current = false;
                    return;
                  }
                  setPicking(position);
                }}
              >
                <span className="slot-number numeric">{position + 1}</span>
                <CharacterCardBody
                  character={member}
                  traitsId={`${statsId}-traits`}
                >
                  {member && (
                    <CharacterStatGrid
                      id={statsId}
                      element={member.element}
                      values={member.stats}
                    />
                  )}
                </CharacterCardBody>
              </button>
            </li>
          );
        })}
      </ol>
      {activeDrag && draggedMember && (
        <div
          className="ally-drag-ghost"
          aria-hidden="true"
          style={{
            transform: `translate3d(${activeDrag.x + 12}px, ${activeDrag.y + 12}px, 0)`,
          }}
        >
          <span className="muted numeric">站位 {activeDrag.from + 1}</span>
          <strong>{draggedMember.name}</strong>
          {activeDrag.over !== null && activeDrag.over !== activeDrag.from && (
            <span className="ally-drag-target numeric">
              → 站位 {activeDrag.over + 1}
            </span>
          )}
        </div>
      )}
      {picking !== undefined && (
        <CharacterPicker
          index={picking}
          roster={roster}
          slots={slots}
          onClose={() => setPicking(undefined)}
          onSelect={(id) => {
            const next: TeamSlots = [...slots];
            next[picking] = id;
            onChange(next);
          }}
        />
      )}
    </section>
  );
}
