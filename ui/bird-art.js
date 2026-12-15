// The courier: a plump little robin-ish songbird, drawn facing right.
// Parts carry class names so bird.js can animate them (wings, head, eyelid, legs, letter).
// Origin (0,0) is the middle of the body; feet touch y = 54.

export const BIRD_VIEWBOX = { x: -100, y: -112, w: 220, h: 172 };

export function birdSVG({ withLetter = true, uid = 'b' } = {}) {
  const v = BIRD_VIEWBOX;
  return `
<svg class="bird-svg" viewBox="${v.x} ${v.y} ${v.w} ${v.h}" width="${v.w}" height="${v.h}" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
  <defs>
    <linearGradient id="${uid}-back" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#9b6239"/><stop offset="1" stop-color="#744226"/>
    </linearGradient>
    <linearGradient id="${uid}-breast" x1="0" y1="0" x2="0.3" y2="1">
      <stop offset="0" stop-color="#d47a43"/><stop offset="1" stop-color="#b85a2e"/>
    </linearGradient>
    <linearGradient id="${uid}-wing" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#7a4628"/><stop offset="1" stop-color="#5a321c"/>
    </linearGradient>
    <linearGradient id="${uid}-paper" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#fbf4e4"/><stop offset="1" stop-color="#ecdcbc"/>
    </linearGradient>
  </defs>

  <g class="bird-root" stroke-linejoin="round" stroke-linecap="round">
    <!-- far wing (behind the body), only shown in flight -->
    <g class="wing-far" transform="translate(8 -20)" opacity="0">
      <g class="wing-far-flap">
        <path d="M 8 0 C 10 -28, 2 -58, -18 -80 C -22 -73, -27 -71, -32 -70 C -31 -64, -35 -60, -40 -59 C -37 -53, -41 -48, -46 -46 C -37 -36, -28 -18, -18 0 Z"
              fill="#4d2a17" stroke="#3a2012" stroke-width="2.5"/>
      </g>
    </g>

    <!-- tail -->
    <g class="tail" transform="translate(-38 4)">
      <g class="tail-flick">
        <path d="M 2 -6 L -40 -18 C -45 -12, -44 -4, -40 0 C -45 4, -44 12, -38 15 L 2 10 Z"
              fill="#5e3720" stroke="#3f2414" stroke-width="2.5"/>
        <path d="M -4 -2 L -34 -8 M -4 4 L -34 7" stroke="#3f2414" stroke-width="1.4" fill="none" opacity="0.6"/>
      </g>
    </g>

    <!-- legs -->
    <g class="legs" transform="translate(2 30)">
      <g class="legs-inner">
        <path d="M -6 0 L -8 22 M -8 22 L -15 25 M -8 22 L -2 25 M -8 22 L -9 26
                 M 8 0 L 7 22 M 7 22 L 0 25 M 7 22 L 13 25 M 7 22 L 6 26"
              stroke="#7b4f33" stroke-width="2.6" fill="none"/>
      </g>
    </g>

    <!-- body -->
    <g class="body">
      <path d="M -44 4 C -44 -26, -14 -40, 14 -38 C 40 -36, 50 -14, 46 8 C 42 30, 18 40, -6 38 C -30 36, -44 24, -44 4 Z"
            fill="url(#${uid}-back)" stroke="#4a2c1a" stroke-width="3"/>
      <path d="M -10 34 C 14 38, 40 24, 45 4 C 47 -10, 42 -22, 34 -28 C 38 -8, 26 16, -10 34 Z"
            fill="url(#${uid}-breast)"/>
      <path d="M -14 36 C 4 40, 22 36, 34 26 C 20 32, 2 34, -14 36 Z" fill="#f2dfbd" opacity="0.9"/>
      <path d="M -44 4 C -44 -26, -14 -40, 14 -38 C 40 -36, 50 -14, 46 8 C 42 30, 18 40, -6 38 C -30 36, -44 24, -44 4 Z"
            fill="none" stroke="#4a2c1a" stroke-width="3"/>
    </g>

    <!-- head -->
    <g class="head" transform="translate(30 -34)">
      <g class="head-tilt">
        <circle cx="0" cy="0" r="24" fill="url(#${uid}-back)" stroke="#4a2c1a" stroke-width="3"/>
        <path d="M 6 22 C 18 18, 25 8, 23 -2 C 18 6, 10 12, -4 14 C -2 18, 1 21, 6 22 Z" fill="url(#${uid}-breast)"/>
        <circle cx="3" cy="7" r="5.5" fill="#e9967b" opacity="0.5"/>
        <path class="beak" d="M 20 -7 L 37 -1 L 20 5 Z" fill="#dfa543" stroke="#8a5a14" stroke-width="2.2"/>
        <path d="M 21 -1 L 34 -1" stroke="#8a5a14" stroke-width="1.2" opacity="0.7"/>
        <g class="eye">
          <circle cx="9" cy="-6" r="4.6" fill="#1e120a"/>
          <circle cx="10.6" cy="-7.6" r="1.5" fill="#fff"/>
          <ellipse class="eyelid" cx="9" cy="-6" rx="5.4" ry="5.4" fill="#8a5432" transform="translate(9 -11.4) scale(1 0) translate(-9 11.4)"/>
        </g>
      </g>
    </g>

    <!-- near wing: folded (perched) and open (flying) -->
    <g class="wing-near" transform="translate(-2 -16)">
      <g class="wing-fold">
        <path d="M -4 -2 C 20 -4, 28 16, 16 30 C 2 42, -28 38, -52 22 C -40 18, -26 4, -4 -2 Z"
              fill="url(#${uid}-wing)" stroke="#3f2414" stroke-width="2.6"/>
        <path d="M -2 6 C 8 6, 14 12, 14 18" stroke="#c08a5a" stroke-width="3" fill="none" opacity="0.8"/>
        <path d="M -12 26 C -22 27, -34 25, -44 20 M -6 18 C -18 20, -30 18, -40 14 M 2 30 C -8 33, -16 33, -26 31"
              stroke="#2f1a0e" stroke-width="1.6" fill="none" opacity="0.55"/>
      </g>
      <g class="wing-open" opacity="0">
        <g class="wing-open-flap">
          <path d="M 10 0 C 12 -32, 2 -66, -24 -94 C -28 -86, -33 -84, -39 -82 C -37 -75, -42 -71, -48 -69 C -44 -62, -48 -56, -55 -54 C -44 -42, -33 -20, -22 0 Z"
                fill="url(#${uid}-wing)" stroke="#3f2414" stroke-width="2.6"/>
          <path d="M 4 -6 C 6 -24, 0 -42, -10 -54" stroke="#c08a5a" stroke-width="3.2" fill="none" opacity="0.8"/>
          <path d="M -14 -60 L -34 -78 M -18 -48 L -42 -64 M -18 -34 L -46 -50 M -14 -18 L -40 -30"
                stroke="#2f1a0e" stroke-width="1.6" fill="none" opacity="0.5"/>
        </g>
      </g>
    </g>

    ${withLetter ? `
    <!-- the letter, held by one corner in the beak -->
    <g class="letter" transform="translate(64 -35)">
      <g class="letter-swing">
        <g transform="rotate(8)">
          <rect x="-6" y="2" width="44" height="30" rx="2.5" fill="url(#${uid}-paper)" stroke="#6b4a33" stroke-width="2.2"/>
          <path d="M -5 4 L 16 19 L 37 4" fill="none" stroke="#6b4a33" stroke-width="1.8"/>
          <circle cx="16" cy="19" r="4.6" fill="#a8352a" stroke="#6e1f16" stroke-width="1.4"/>
          <rect x="27" y="23" width="7" height="6" fill="#7d8b6a" opacity="0.8"/>
        </g>
      </g>
    </g>` : ''}
  </g>
</svg>`;
}
