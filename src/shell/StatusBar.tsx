/** Fixed 26px bottom IDE status bar with live desktop diagnostics and telemetry. */
import { useState } from 'react';
import { checkDesktop } from '../desktop/client';
import type { ThemeMode } from './TitleBar';

type EngineState =
  | { kind: 'idle' }
  | { kind: 'pending' }
  | { kind: 'ready'; version: string }
  | { kind: 'failed'; message: string };

export function StatusBar({
  gameVersion,
  characterCount,
  accountLabel,
  theme,
}: {
  gameVersion?: string;
  characterCount?: number;
  accountLabel?: string;
  theme: ThemeMode;
}) {
  const [engine, setEngine] = useState<EngineState>({ kind: 'idle' });

  async function runDiagnostics() {
    setEngine({ kind: 'pending' });
    try {
      const { version } = await checkDesktop();
      setEngine({ kind: 'ready', version });
    } catch (error) {
      const badResponse =
        error instanceof Error && error.message === 'INVALID_DESKTOP_STATUS';
      setEngine({
        kind: 'failed',
        message: badResponse ? '版本读取异常' : '离线预览模式',
      });
    }
  }

  const engineLabel =
    engine.kind === 'idle'
      ? '引擎就绪 · 点击检测连接'
      : engine.kind === 'pending'
        ? '正在检测桌面连接…'
        : engine.kind === 'ready'
          ? `桌面已连接 · v${engine.version}`
          : engine.message;

  const dotState =
    engine.kind === 'ready' ? 'ok' : engine.kind === 'failed' ? 'warn' : 'idle';

  return (
    <footer className="statusbar" aria-label="状态栏">
      <div className="statusbar-group">
        <button
          type="button"
          className="statusbar-btn"
          onClick={() => void runDiagnostics()}
          disabled={engine.kind === 'pending'}
          title="检测桌面连接与后端版本"
        >
          <span
            className="status-dot"
            data-state={dotState}
            aria-hidden="true"
          />
          <span role="status">{engineLabel}</span>
        </button>
        {gameVersion && (
          <span className="statusbar-item numeric">
            DATA {gameVersion}
            {characterCount !== undefined ? ` · ${characterCount} 形态` : ''}
          </span>
        )}
      </div>
      <div className="statusbar-group">
        {accountLabel && (
          <span className="statusbar-item numeric">UID {accountLabel}</span>
        )}
        <span className="statusbar-item">
          {theme === 'dark' ? 'IPC TERMINAL' : 'PORCELAIN AUDIT'}
        </span>
        <span className="statusbar-item numeric">Ctrl+K</span>
      </div>
    </footer>
  );
}
