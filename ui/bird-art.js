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

// The eagle: a lean, long-winged hunter on the same rig as the robin (same part names, body
// centre at the origin, feet at y = 54).
export function eagleSVG({ withLetter = true, uid = 'e' } = {}) {
  const v = BIRD_VIEWBOX;
  return `
<svg class="bird-svg" viewBox="${v.x} ${v.y} ${v.w} ${v.h}" width="${v.w}" height="${v.h}" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
  <defs>
    <linearGradient id="${uid}-body" x1="0" y1="0" x2="0.2" y2="1">
      <stop offset="0" stop-color="#4e301a"/><stop offset=".55" stop-color="#2a170a"/><stop offset="1" stop-color="#140a04"/>
    </linearGradient>
    <linearGradient id="${uid}-wing" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#3c2414"/><stop offset="1" stop-color="#120802"/>
    </linearGradient>
    <linearGradient id="${uid}-head" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffffff"/><stop offset="1" stop-color="#d6cdbc"/>
    </linearGradient>
    <linearGradient id="${uid}-beak" x1="0" y1="0" x2="0.4" y2="1">
      <stop offset="0" stop-color="#ffd447"/><stop offset=".6" stop-color="#e2960e"/><stop offset="1" stop-color="#9c6004"/>
    </linearGradient>
    <linearGradient id="${uid}-paper" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#fbf4e4"/><stop offset="1" stop-color="#ecdcbc"/>
    </linearGradient>
  </defs>

  <g class="bird-root" stroke-linejoin="round" stroke-linecap="round">
    <!-- far wing -->
    <g class="wing-far" transform="translate(8 -22)" opacity="0">
      <g class="wing-far-flap">
        <path d="M 10 0 C 18 -34, 10 -72, -12 -104 L -18 -94 L -22 -110 L -30 -96 L -37 -110 L -42 -92 L -51 -104 L -54 -84 L -64 -92 L -62 -72 L -73 -74 L -66 -58 L -76 -52 L -62 -44 C -48 -32, -34 -14, -22 0 Z"
              fill="#120802" stroke="#060301" stroke-width="2.4"/>
      </g>
    </g>

    <!-- a narrow white tail -->
    <g class="tail" transform="translate(-50 0)">
      <g class="tail-flick">
        <path d="M 4 -6 L -38 -12 L -44 -6 L -40 -1 L -46 4 L -40 9 L -44 14 L -36 16 L 4 6 Z"
              fill="#f1ece0" stroke="#6f6454" stroke-width="2.2"/>
        <path d="M -4 -2 L -36 -6 M -4 3 L -40 4 M -4 6 L -34 12" stroke="#a49883" stroke-width="1.2" fill="none"/>
      </g>
    </g>

    <!-- feathered thighs, scaled yellow feet, long black talons -->
    <g class="legs" transform="translate(4 24)">
      <g class="legs-inner">
        <path d="M -16 -12 C -20 4, -14 14, -5 15 L 2 -8 Z M 4 -12 C 2 6, 8 15, 16 14 L 19 -10 Z" fill="#2a170a" stroke="#0a0502" stroke-width="1.6"/>
        <path d="M -5 14 L -7 24 M 10 13 L 10 24" stroke="#e5a21e" stroke-width="5" fill="none"/>
        <path d="M -7 24 L -16 26 M -7 24 L 1 27 M 10 24 L 3 27 M 10 24 L 19 26" stroke="#e5a21e" stroke-width="3.4" fill="none"/>
        <path d="M -16 26 c -3 0 -5 2 -5 4.5 M 1 27 c 2.6 0 4 1.6 4 3.6 M 3 27 c -2.6 0 -4 1.6 -4 3.6 M 19 26 c 3 0 5 2 5 4.5"
              stroke="#0a0502" stroke-width="2.4" fill="none"/>
      </g>
    </g>

    <!-- body: long and lean, leaning into the hunt -->
    <g class="body">
      <path d="M -62 0 C -48 -16, -18 -28, 12 -31 C 34 -33, 48 -22, 46 -6 C 44 10, 26 20, 0 20 C -24 20, -48 12, -62 0 Z"
            fill="url(#${uid}-body)" stroke="#0a0502" stroke-width="2.8"/>
      <path d="M 18 -8 l 5 5 l 5 -5 M 32 -4 l 4 4 l 4 -4 M 10 4 l 5 5 l 5 -5 M 26 8 l 4 4 l 4 -4 M -6 10 l 5 5 l 5 -5"
            stroke="#0a0502" stroke-width="1.4" fill="none" opacity="0.6"/>
    </g>

    <!-- head: flat skull, glaring brow, a great hooked beak -->
    <g class="head" transform="translate(36 -38)">
      <g class="head-tilt">
        <path d="M -22 8 L -18 18 L -12 12 L -8 20 L -2 13 L 4 19 L 8 11 Z" fill="#e8e1d2" stroke="#6f6454" stroke-width="1.4"/>
        <path d="M -22 2 C -22 -10, -12 -17, 2 -17 C 14 -17, 22 -12, 26 -4 L 26 4 C 20 12, 8 15, -4 15 C -14 15, -21 10, -22 2 Z"
              fill="url(#${uid}-head)" stroke="#6f6454" stroke-width="2.2"/>
        <path class="beak" d="M 16 -10 C 34 -14, 50 -4, 47 13 C 45 20, 38 20, 37 13 C 36 7, 30 6, 18 7 Z"
              fill="url(#${uid}-beak)" stroke="#6e4204" stroke-width="2.1"/>
        <path d="M 18 -8 C 21 -4, 21 2, 18 6 M 19 4 L 34 5" stroke="#6e4204" stroke-width="1.3" fill="none" opacity="0.85"/>
        <g class="eye">
          <circle cx="9" cy="-6" r="3.8" fill="#f7c40f" stroke="#2e2208" stroke-width="1"/>
          <circle cx="10" cy="-5.4" r="2.1" fill="#060301"/>
          <ellipse class="eyelid" cx="9" cy="-6" rx="5.4" ry="5.4" fill="#e2dacb" transform="translate(9 -11.4) scale(1 0) translate(-9 11.4)"/>
        </g>
        <!-- the brow comes down over the eye: that's the glare -->
        <path d="M -8 -10 C 2 -16, 14 -15, 25 -7 L 23 -2 C 16 -6, 8 -8, -6 -6 Z" fill="#9a8f7c" stroke="#4a4234" stroke-width="1.3"/>
      </g>
    </g>

    <!-- near wing: a long blade along the back, or spread huge in flight -->
    <g class="wing-near" transform="translate(-2 -18)">
      <g class="wing-fold">
        <path d="M -2 -6 C 24 -10, 30 10, 16 20 C 0 28, -46 24, -90 12 C -66 6, -36 -4, -2 -6 Z"
              fill="url(#${uid}-wing)" stroke="#060301" stroke-width="2.4"/>
        <path d="M 2 2 C 12 2, 18 8, 18 14" stroke="#6a4428" stroke-width="2.6" fill="none" opacity="0.8"/>
        <path d="M -16 22 C -38 22, -60 18, -82 12 M -10 14 C -30 14, -50 10, -70 6" stroke="#000" stroke-width="1.5" fill="none" opacity="0.6"/>
      </g>
      <g class="wing-open" opacity="0">
        <g class="wing-open-flap">
          <path d="M 10 0 C 18 -34, 10 -72, -12 -104 L -18 -94 L -22 -110 L -30 -96 L -37 -110 L -42 -92 L -51 -104 L -54 -84 L -64 -92 L -62 -72 L -73 -74 L -66 -58 L -76 -52 L -62 -44 C -48 -32, -34 -14, -22 0 Z"
                fill="url(#${uid}-wing)" stroke="#060301" stroke-width="2.4"/>
          <path d="M 7 -4 C 10 -28, 4 -52, -8 -70 L -28 -58 C -19 -40, -14 -20, -14 0 Z" fill="#5a3a20" opacity="0.75"/>
          <path d="M -14 -78 L -26 -100 M -22 -66 L -46 -94 M -28 -54 L -60 -78 M -30 -40 L -68 -56"
                stroke="#000" stroke-width="1.6" fill="none" opacity="0.6"/>
        </g>
      </g>
    </g>

    ${withLetter ? `
    <!-- the letter, clamped in the hooked beak -->
    <g class="letter" transform="translate(70 -30)">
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

// The dragon: black scales, bone horns, an ember eye. The neck arches up and the head bears
// down; long bat wings with a wrist claw and finger bones. Same rig as the birds.
const DRAGON_WING = 'M 8 0 C 14 -30, 4 -56, -14 -74 L -30 -124 Q -42 -100 -64 -112 Q -70 -90 -94 -88 Q -88 -66 -108 -54 Q -86 -40 -80 -20 Q -60 -14 -44 4 Z';
export function dragonSVG({ withLetter = true, uid = 'd' } = {}) {
  const v = BIRD_VIEWBOX;
  const bones = (stroke, w) => `
          <path d="M 8 0 C 14 -30, 4 -56, -14 -74" stroke="${stroke}" stroke-width="${w + 2}" fill="none"/>
          <path d="M -14 -74 L -30 -124 M -14 -74 L -64 -112 M -14 -74 L -94 -88 M -14 -74 L -108 -54 M -14 -74 L -80 -20" stroke="${stroke}" stroke-width="${w}" fill="none"/>`;
  return `
<svg class="bird-svg" viewBox="${v.x} ${v.y} ${v.w} ${v.h}" width="${v.w}" height="${v.h}" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
  <defs>
    <linearGradient id="${uid}-body" x1="0" y1="0" x2="0.15" y2="1">
      <stop offset="0" stop-color="#3b3532"/><stop offset=".5" stop-color="#181413"/><stop offset="1" stop-color="#060505"/>
    </linearGradient>
    <linearGradient id="${uid}-belly" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#4f4842"/><stop offset="1" stop-color="#26211e"/>
    </linearGradient>
    <linearGradient id="${uid}-membrane" x1="0" y1="1" x2="0.3" y2="0">
      <stop offset="0" stop-color="#0a0707"/><stop offset=".55" stop-color="#1d1514"/><stop offset="1" stop-color="#3a2421"/>
    </linearGradient>
    <linearGradient id="${uid}-horn" x1="1" y1="1" x2="0" y2="0">
      <stop offset="0" stop-color="#e6dcc4"/><stop offset="1" stop-color="#6e634f"/>
    </linearGradient>
    <linearGradient id="${uid}-eye" x1="0" y1="0" x2="1" y2="0">
      <stop offset="0" stop-color="#ff5a10"/><stop offset=".6" stop-color="#ffc23a"/><stop offset="1" stop-color="#fff0a0"/>
    </linearGradient>
    <linearGradient id="${uid}-paper" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#fbf4e4"/><stop offset="1" stop-color="#ecdcbc"/>
    </linearGradient>
  </defs>

  <g class="bird-root" stroke-linejoin="round" stroke-linecap="round">
    <!-- far wing, in shadow -->
    <g class="wing-far" transform="translate(10 -22)" opacity="0">
      <g class="wing-far-flap"><g transform="scale(1.25)">
        <path d="${DRAGON_WING}" fill="#070505" stroke="#000" stroke-width="2.4"/>
        ${bones('#2e2826', 2.6)}
      </g></g>
    </g>

    <!-- a long tail sweeping down to a barbed spade -->
    <g class="tail" transform="translate(-46 2)">
      <g class="tail-flick">
        <path d="M 4 -8 C -12 -7, -26 2, -36 14 C -42 22, -48 30, -56 34 C -44 36, -36 30, -28 22 C -18 12, -8 8, 4 7 Z"
              fill="url(#${uid}-body)" stroke="#000" stroke-width="2.2"/>
        <path d="M -54 31 L -60 20 L -64 32 L -76 40 L -60 42 Z" fill="#141110" stroke="#000" stroke-width="2"/>
        <path d="M -10 -7 l -2 -6 l -4 6 M -22 -3 l -3 -6 l -3 7 M -32 5 l -5 -4 l -1 7" fill="#141110" stroke="#000" stroke-width="1.3"/>
      </g>
    </g>

    <!-- haunches and clawed feet -->
    <g class="legs" transform="translate(2 30)">
      <g class="legs-inner">
        <path d="M -34 -16 C -40 -2, -32 7, -22 8 L -24 22 L -16 23 L -15 8 C -11 0, -14 -10, -20 -16 Z" fill="url(#${uid}-body)" stroke="#000" stroke-width="2"/>
        <path d="M 12 -16 C 10 -4, 12 4, 17 8 L 15 22 L 22 23 L 22 8 C 25 0, 24 -10, 20 -16 Z" fill="url(#${uid}-body)" stroke="#000" stroke-width="2"/>
        <path d="M -24 22 L -30 24 M -20 23 L -20 26 M -16 23 L -11 25 M 15 22 L 10 24 M 19 23 L 19 26 M 22 23 L 27 25" stroke="#141110" stroke-width="3.4" fill="none"/>
        <path d="M -30 24 c -2 0 -4 1.5 -4 3.5 M -20 26 c 0 1.6 -1 2.8 -2.4 3 M -11 25 c 2 0 3.5 1.4 3.5 3.3 M 10 24 c -2 0 -3.5 1.4 -3.5 3.3 M 19 26 c 0 1.6 -1 2.8 -2.4 3 M 27 25 c 2 0 4 1.5 4 3.5"
              stroke="#e6dcc4" stroke-width="1.9" fill="none"/>
      </g>
    </g>

    <!-- body and an arched neck, plated underneath, spined along the back -->
    <g class="body">
      <path d="M -50 0 C -40 -14, -20 -20, -2 -18 C 10 -17, 18 -30, 24 -44 C 28 -54, 38 -58, 44 -52 C 46 -46, 40 -40, 36 -32 C 34 -26, 36 -12, 34 -2 C 32 10, 20 18, 2 20 C -22 21, -42 14, -50 0 Z"
            fill="url(#${uid}-body)" stroke="#000" stroke-width="2.8"/>
      <path d="M 40 -44 C 36 -38, 31 -30, 30 -20 C 30 -6, 26 6, 14 12 C 0 17, -24 16, -38 10 C -22 11, -2 9, 10 4 C 22 -1, 25 -12, 26 -22 C 27 -32, 32 -40, 36 -48 Z"
            fill="url(#${uid}-belly)" stroke="#000" stroke-width="1.4"/>
      <path d="M 28 -34 l 7 2 M 26 -24 l 7 1 M 26 -14 l 7 0 M 24 -4 l 6 -2 M 18 4 l 5 -3 M 8 9 l 4 -4 M -4 12 l 3 -4 M -16 12 l 2 -4"
            stroke="#0d0b0a" stroke-width="1.3" fill="none"/>
      <path d="M -44 -6 l 1 -8 l 5 6 M -32 -13 l 2 -9 l 5 7 M -18 -18 l 3 -10 l 4 9 M -4 -18 l 4 -10 l 4 9 M 10 -22 l 6 -8 l 1 9 M 17 -33 l 7 -6 l 0 9 M 23 -45 l 7 -5 l -1 9 M 32 -55 l 6 -3 l -2 7"
            fill="#0d0b0a" stroke="#000" stroke-width="1.4"/>
      <path d="M -40 -10 C -26 -18, -10 -19, 2 -17 C 12 -18, 18 -30, 24 -44" stroke="#6a625c" stroke-width="1.2" fill="none" opacity="0.55"/>
      <path d="M -30 0 q 4 -3 8 0 M -16 -6 q 4 -3 8 0 M -22 8 q 4 -3 8 0 M -6 2 q 4 -3 8 0 M 14 -14 q 3 -3 6 0 M 20 -28 q 3 -3 6 0"
            stroke="#55504b" stroke-width="1.2" fill="none" opacity="0.6"/>
    </g>

    <!-- head: long and angular, horns swept back, bearing down -->
    <g class="head" transform="translate(48 -48) rotate(28)">
      <g class="head-tilt">
        <path d="M -6 -9 C -22 -14, -38 -16, -56 -12 C -38 -8, -24 -4, -14 0 Z" fill="url(#${uid}-horn)" stroke="#3a3428" stroke-width="1.5"/>
        <path d="M 0 -13 C -14 -22, -30 -28, -50 -26 C -32 -20, -18 -14, -8 -7 Z" fill="url(#${uid}-horn)" stroke="#3a3428" stroke-width="1.5"/>
        <path d="M -14 2 C -16 -8, -8 -15, 4 -15 L 22 -11 L 38 -5 C 43 -3, 43 3, 39 5 L 26 7 L 28 11 L 20 9 L 16 13 C 8 15, -4 14, -9 11 C -12 9, -14 6, -14 2 Z"
              fill="url(#${uid}-body)" stroke="#000" stroke-width="2.2"/>
        <path class="beak" d="M 20 8 L 38 5 C 39 8, 35 10, 30 10 L 18 12 Z" fill="#0d0b0a" stroke="#000" stroke-width="1.4"/>
        <path d="M 24 7 l 1.4 3.2 l 1.4 -3.4 M 30 6.2 l 1.2 3 l 1.2 -3.2 M 35 5.6 l 1 2.4 l 1 -2.6" fill="#efe6d0" stroke="#efe6d0" stroke-width=".7"/>
        <circle cx="36" cy="-2" r="1.3" fill="#000"/>
        <path d="M 16 -11 C 24 -10, 32 -7, 38 -5" stroke="#6a625c" stroke-width="1.1" fill="none" opacity="0.6"/>
        <g class="eye">
          <path d="M 3 -5.5 Q 9.5 -10 16 -5.5 Q 9.5 -2.5 3 -5.5 Z" fill="url(#${uid}-eye)" stroke="#000" stroke-width="1"/>
          <path d="M 10 -8.2 L 10 -3.4" stroke="#000" stroke-width="1.6"/>
          <ellipse class="eyelid" cx="9" cy="-6" rx="5.4" ry="5.4" fill="#1a1615" transform="translate(9 -11.4) scale(1 0) translate(-9 11.4)"/>
        </g>
        <path d="M -3 -9 C 5 -14, 13 -13, 21 -9 L 18 -5 C 12 -8, 6 -9, -1 -6 Z" fill="#0d0b0a" stroke="#000" stroke-width="1.1"/>
        <path d="M -12 7 l -9 5 l 8 0 M -10 11 l -6 8 l 7 -4" fill="#141110" stroke="#000" stroke-width="1.1"/>
      </g>
    </g>

    <!-- near wing: folded high with the wrist claw up, or spread wide in flight -->
    <g class="wing-near" transform="translate(-2 -18)">
      <g class="wing-fold">
        <path d="M 6 0 C 8 -18, 4 -34, -6 -48 L -14 -40 C -30 -28, -52 -8, -68 12 Q -54 8 -44 16 Q -32 8 -20 14 Q -8 6 6 0 Z"
              fill="url(#${uid}-membrane)" stroke="#000" stroke-width="2.2"/>
        <path d="M 6 0 C 8 -18, 4 -34, -6 -48" stroke="#1a1615" stroke-width="4.6" fill="none"/>
        <path d="M -6 -48 L -68 12 M -6 -48 L -44 16 M -6 -48 L -20 14" stroke="#1a1615" stroke-width="2.6" fill="none"/>
        <path d="M -6 -48 l 4 -9 l 1 8" fill="#e6dcc4" stroke="#3a3428" stroke-width="1"/>
      </g>
      <g class="wing-open" opacity="0">
        <g class="wing-open-flap"><g transform="scale(1.25)">
          <path d="${DRAGON_WING}" fill="url(#${uid}-membrane)" stroke="#000" stroke-width="2.4"/>
          <path d="M -30 -60 C -48 -64, -70 -64, -90 -60 M -34 -40 C -50 -42, -66 -36, -80 -28 M -24 -94 C -36 -92, -50 -94, -60 -100" stroke="#5a2420" stroke-width="1.1" fill="none" opacity="0.55"/>
          ${bones('#4a423e', 2.8)}
          <path d="M -14 -74 l 7 -9 l 0 9" fill="#e6dcc4" stroke="#3a3428" stroke-width="1"/>
          <path d="M 8 0 C 14 -30, 4 -56, -14 -74" stroke="#7a726c" stroke-width="1" fill="none" opacity="0.7"/>
        </g></g>
      </g>
    </g>

    ${withLetter ? `
    <!-- the letter, held in the jaws -->
    <g class="letter" transform="translate(70 -33)">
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

/** The chosen courier's artwork. */
export function courierSVG(kind, opts) {
  if (kind === 'dragon') return dragonSVG(opts);
  return kind === 'eagle' ? eagleSVG(opts) : birdSVG(opts);
}
