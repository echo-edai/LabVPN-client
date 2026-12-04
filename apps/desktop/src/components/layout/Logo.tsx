/** LabVPN mark: interlocking dual-channel aperture (Local/Campus + Global Tunnel). */
export function Logo({ size = 34, className }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 64 64"
      fill="none"
      className={className}
      aria-label="LabVPN"
    >
      <defs>
        <linearGradient id="labvpn-squircle" x1="6" y1="4" x2="58" y2="60" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#262422" />
          <stop offset="0.55" stopColor="#191816" />
          <stop offset="1" stopColor="#101010" />
        </linearGradient>
        <linearGradient id="labvpn-bone" x1="16" y1="20" x2="40" y2="48" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor="#FAF8F3" />
          <stop offset="1" stopColor="#DDD7CC" />
        </linearGradient>
      </defs>
      {/* Matte obsidian squircle with hairline inner bevel */}
      <rect x="2" y="2" width="60" height="60" rx="15" fill="url(#labvpn-squircle)" />
      <rect
        x="2.75"
        y="2.75"
        width="58.5"
        height="58.5"
        rx="14.25"
        stroke="white"
        strokeOpacity="0.11"
        strokeWidth="1.5"
      />
      {/* Lower-left Local / L-channel */}
      <path
        d="M17.5 23.5V39.5C17.5 43.366 20.634 46.5 24.5 46.5H40.5"
        stroke="url(#labvpn-bone)"
        strokeWidth="5.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {/* Upper-right Tunnel / inverted bracket */}
      <path
        d="M23.5 17.5H39.5C43.366 17.5 46.5 20.634 46.5 24.5V40.5"
        stroke="var(--brand, #d97757)"
        strokeWidth="5.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      {/* Central split-routing vector bridge */}
      <path
        d="M27.5 36.5L36.5 27.5"
        stroke="url(#labvpn-bone)"
        strokeWidth="5.2"
        strokeLinecap="round"
      />
    </svg>
  );
}
