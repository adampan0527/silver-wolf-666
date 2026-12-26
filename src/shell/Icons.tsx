/** Crisp 16px offline SVG icons for the Windows App Shell chrome. */
import type { SVGProps } from 'react';

type IconProps = SVGProps<SVGSVGElement>;

function Svg({ children, ...props }: IconProps) {
  return (
    <svg
      width="16"
      height="16"
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      {...props}
    >
      {children}
    </svg>
  );
}

export function SearchIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <circle cx="7.25" cy="7.25" r="4.5" />
      <path d="m10.75 10.75 3 3" />
    </Svg>
  );
}

export function ThemeSunIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <circle cx="8" cy="8" r="2.75" />
      <path d="M8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1.1 1.1M11.5 11.5l1.1 1.1M12.6 3.4l-1.1 1.1M4.5 11.5l-1.1 1.1" />
    </Svg>
  );
}

export function ThemeMoonIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <path d="M12.75 9.85A5.25 5.25 0 0 1 6.15 3.25a5.5 5.5 0 1 0 6.6 6.6Z" />
    </Svg>
  );
}

export function WinMinimizeIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <path d="M1 5h8" stroke="currentColor" strokeWidth="1" />
    </svg>
  );
}

export function WinMaximizeIcon({ maximized }: { maximized: boolean }) {
  return maximized ? (
    <svg
      width="10"
      height="10"
      viewBox="0 0 10 10"
      fill="none"
      aria-hidden="true"
    >
      <rect
        x="1.5"
        y="3"
        width="5.5"
        height="5.5"
        stroke="currentColor"
        strokeWidth="1"
      />
      <path d="M3 3V1.5h5.5V7H7" stroke="currentColor" strokeWidth="1" />
    </svg>
  ) : (
    <svg
      width="10"
      height="10"
      viewBox="0 0 10 10"
      fill="none"
      aria-hidden="true"
    >
      <rect
        x="1.5"
        y="1.5"
        width="7"
        height="7"
        stroke="currentColor"
        strokeWidth="1"
      />
    </svg>
  );
}

export function WinCloseIcon() {
  return (
    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
      <path
        d="M1.5 1.5 8.5 8.5M8.5 1.5l-7 7"
        stroke="currentColor"
        strokeWidth="1.1"
      />
    </svg>
  );
}
