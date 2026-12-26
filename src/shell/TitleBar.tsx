/** Custom 36px frameless Windows titlebar with Ctrl+K trigger and native controls. */
import { useEffect, useState } from 'react';
import appIconUrl from '../assets/brand/app-icon.png';
import {
  SearchIcon,
  ThemeMoonIcon,
  ThemeSunIcon,
  WinCloseIcon,
  WinMaximizeIcon,
  WinMinimizeIcon,
} from './Icons';
import {
  closeWindow,
  minimizeWindow,
  subscribeMaximized,
  toggleMaximizeWindow,
} from './windowControls';

export type ThemeMode = 'dark' | 'light';

export function TitleBar({
  pageTitle,
  accountLabel,
  theme,
  onToggleTheme,
  onOpenPalette,
  onOpenAccount,
}: {
  pageTitle: string;
  accountLabel?: string;
  theme: ThemeMode;
  onToggleTheme: () => void;
  onOpenPalette: () => void;
  onOpenAccount: () => void;
}) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => subscribeMaximized(setMaximized), []);

  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="titlebar-brand" data-tauri-drag-region>
        <img
          className="titlebar-logo"
          src={appIconUrl}
          alt=""
          width={20}
          height={20}
          aria-hidden="true"
        />
        <span className="titlebar-name" data-tauri-drag-region>
          silver-wolf-666
        </span>
        <span className="titlebar-sep" aria-hidden="true">
          /
        </span>
        <span className="titlebar-view" data-tauri-drag-region>
          {pageTitle}
        </span>
      </div>

      <div className="titlebar-center" data-tauri-drag-region>
        <button
          type="button"
          className="titlebar-search"
          onClick={onOpenPalette}
          aria-label="打开命令面板 (Ctrl+K)"
        >
          <SearchIcon />
          <span>快速跳转页面或角色…</span>
          <kbd className="titlebar-kbd">Ctrl+K</kbd>
        </button>
      </div>

      <div className="titlebar-right">
        {accountLabel && (
          <button
            type="button"
            className="btn-ghost titlebar-account"
            onClick={onOpenAccount}
            title="管理或切换游戏账号"
          >
            {accountLabel}
          </button>
        )}
        <button
          type="button"
          className="btn-ghost titlebar-icon-btn"
          onClick={onToggleTheme}
          title={
            theme === 'dark'
              ? '切换至浅色模式 (IPC Porcelain Audit)'
              : '切换至深色模式 (IPC Strategic Terminal)'
          }
          aria-label={theme === 'dark' ? '切换浅色主题' : '切换深色主题'}
        >
          {theme === 'dark' ? <ThemeSunIcon /> : <ThemeMoonIcon />}
        </button>
        <div className="win-controls" role="group" aria-label="窗口控制">
          <button
            type="button"
            className="win-btn"
            aria-label="最小化"
            onClick={() => void minimizeWindow()}
          >
            <WinMinimizeIcon />
          </button>
          <button
            type="button"
            className="win-btn"
            aria-label={maximized ? '还原窗口' : '最大化'}
            onClick={() => void toggleMaximizeWindow()}
          >
            <WinMaximizeIcon maximized={maximized} />
          </button>
          <button
            type="button"
            className="win-btn win-btn-close"
            aria-label="关闭窗口"
            onClick={() => void closeWindow()}
          >
            <WinCloseIcon />
          </button>
        </div>
      </div>
    </header>
  );
}
