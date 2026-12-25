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

export function TeamIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <circle cx="5.5" cy="5.5" r="2.25" />
      <path d="M1.75 13c0-2.1 1.65-3.5 3.75-3.5s3.75 1.4 3.75 3.5" />
      <circle cx="11.25" cy="6" r="1.75" />
      <path d="M10.25 10c1.95.15 3.5 1.25 3.75 3" />
    </Svg>
  );
}

export function PlannerIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <path d="M2 4h12" />
      <path d="M2 8h12" />
      <path d="M2 12h12" />
      <circle cx="5" cy="4" r="1.4" fill="currentColor" stroke="none" />
      <circle cx="10.5" cy="8" r="1.4" fill="currentColor" stroke="none" />
      <circle cx="7.5" cy="12" r="1.4" fill="currentColor" stroke="none" />
    </Svg>
  );
}

export function CharacterIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <circle cx="8" cy="5.25" r="2.75" />
      <path d="M2.75 13.5c.6-2.55 2.65-4 5.25-4s4.65 1.45 5.25 4" />
    </Svg>
  );
}

export function RelicIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <polygon points="8,1.75 13.75,5.5 11.75,13.5 4.25,13.5 2.25,5.5" />
      <path d="M5.5 6.5h5L8 10.75Z" />
    </Svg>
  );
}

export function LightConeIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <rect x="3.25" y="1.75" width="9.5" height="12.5" rx="1.25" />
      <path d="M6 5.25h4" />
      <path d="M8 5.25v5.5" />
    </Svg>
  );
}

export function ImportIcon(props: IconProps) {
  return (
    <Svg {...props}>
      <path d="M8 2.25v7.5" />
      <path d="M5.25 7.25 8 10l2.75-2.75" />
      <path d="M2.5 11.25v1.75a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1.75" />
    </Svg>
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
