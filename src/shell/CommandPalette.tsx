/** Global Ctrl+K command palette for fast page, side, theme, and roster navigation. */
import { useEffect, useMemo, useRef, useState } from 'react';
import type { NavItem } from './NavRail';
import type { ThemeMode } from './TitleBar';

export interface PaletteAction {
  id: string;
  label: string;
  hint: string;
  keywords: string;
  run: () => void;
}

export function CommandPalette<T extends string>({
  open,
  pages,
  theme,
  onNavigate,
  onSelectSide,
  onToggleTheme,
  onClose,
}: {
  open: boolean;
  pages: readonly NavItem<T>[];
  theme: ThemeMode;
  onNavigate: (page: T) => void;
  onSelectSide: (side: 'ally' | 'enemy') => void;
  onToggleTheme: () => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  const actions = useMemo<PaletteAction[]>(() => {
    const navActions: PaletteAction[] = pages.map(({ id, name }) => ({
      id: `page:${id}`,
      label: `前往「${name}」`,
      hint: '工作页',
      keywords: `${id} ${name}`,
      run: () => onNavigate(id),
    }));
    return [
      ...navActions,
      {
        id: 'side:ally',
        label: '切换至己方编队与 DPR',
        hint: '编队',
        keywords: 'ally team dpr 己方 编队',
        run: () => onSelectSide('ally'),
      },
      {
        id: 'side:enemy',
        label: '切换至敌方编队',
        hint: '编队',
        keywords: 'enemy formation 敌方 编队',
        run: () => onSelectSide('enemy'),
      },
      {
        id: 'theme:toggle',
        label:
          theme === 'dark'
            ? '切换浅色主题 (IPC Porcelain Audit)'
            : '切换深色主题 (IPC Strategic Terminal)',
        hint: '主题',
        keywords: 'theme dark light 主题 浅色 深色',
        run: onToggleTheme,
      },
    ];
  }, [pages, theme, onNavigate, onSelectSide, onToggleTheme]);

  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) return actions;
    return actions.filter(
      (item) =>
        item.label.toLowerCase().includes(needle) ||
        item.keywords.toLowerCase().includes(needle),
    );
  }, [actions, query]);

  const safeCursor =
    filtered.length === 0 ? 0 : Math.min(cursor, filtered.length - 1);

  useEffect(() => {
    if (!open) return;
    setQuery('');
    setCursor(0);
    requestAnimationFrame(() => inputRef.current?.focus());
  }, [open]);

  if (!open) return null;

  function execute(item?: PaletteAction) {
    if (!item) return;
    item.run();
    onClose();
  }

  return (
    <div
      className="palette-backdrop"
      role="presentation"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        className="palette-modal"
        role="dialog"
        aria-modal="true"
        aria-label="命令面板"
      >
        <input
          ref={inputRef}
          type="search"
          className="palette-input"
          value={query}
          placeholder="输入页面名称或命令…"
          onChange={(event) => {
            setQuery(event.target.value);
            setCursor(0);
          }}
          onKeyDown={(event) => {
            if (event.key === 'Escape') {
              event.preventDefault();
              onClose();
            } else if (event.key === 'ArrowDown') {
              event.preventDefault();
              setCursor((c) =>
                filtered.length ? (c + 1) % filtered.length : 0,
              );
            } else if (event.key === 'ArrowUp') {
              event.preventDefault();
              setCursor((c) =>
                filtered.length
                  ? (c - 1 + filtered.length) % filtered.length
                  : 0,
              );
            } else if (event.key === 'Enter') {
              event.preventDefault();
              execute(filtered[safeCursor]);
            }
          }}
        />
        <ul className="palette-list" role="listbox" aria-label="可用命令">
          {filtered.length === 0 ? (
            <li className="palette-empty">未找到匹配命令</li>
          ) : (
            filtered.map((item, index) => (
              <li
                key={item.id}
                role="option"
                aria-selected={index === safeCursor}
              >
                <button
                  type="button"
                  className="palette-item"
                  data-active={index === safeCursor ? 'true' : undefined}
                  onMouseEnter={() => setCursor(index)}
                  onClick={() => execute(item)}
                >
                  <span>{item.label}</span>
                  <span className="palette-hint">{item.hint}</span>
                </button>
              </li>
            ))
          )}
        </ul>
      </div>
    </div>
  );
}
