// Sending: the letter slides into its envelope, the flap folds down, a seal is pressed on,
// and the courier swoops in, takes it in its beak and flies off. Styled per theme in CSS.
import { courierSVG } from './bird-art.js';
import * as sfx from './sound.js';

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const anim = (el, frames, opts) => el.animate(frames, { fill: 'forwards', ...opts }).finished;

// The pieces of the send scene: envelope, letter, seal, courier.
const sceneHTML = (courier, to, subject) => `
    <div class="send-stage">
      <div class="send-env">
        <div class="back"></div>
        <div class="flap behind"></div>
        <div class="sheet-mini">${esc(subject || 'A letter')}</div>
        <div class="front"></div>
        <div class="to-line">${to ? `To ${esc(to)}` : ''}</div>
        <div class="stamp-seal"></div>
      </div>
      <div class="send-bird" style="opacity:0">${courier === 'none' ? '' : courierSVG(courier, { withLetter: false, uid: 'sendbird' })}</div>
    </div>`;

/**
 * Draws the whole send scene once, all but invisibly, while you're still writing, so the
 * first frames of the real animation don't stall while the envelope, seal and courier are
 * drawn for the first time. Also keeps the writing paper on its own layer, ready to fold.
 */
export async function warmSend({ form, scene, courier = 'robin' }) {
  form.style.willChange = 'transform, opacity';
  if (!scene.hidden) return;
  scene.innerHTML = sceneHTML(courier, 'someone', 'A letter');
  scene.classList.add('warming');
  scene.hidden = false;
  const env = scene.querySelector('.send-env');
  env.classList.add('closed');
  const seal = scene.querySelector('.stamp-seal');
  seal.style.opacity = 1;
  scene.querySelector('.send-bird').style.opacity = 1;
  // run each moving part once (briefly) so its layer is set up now rather than mid-send
  seal.animate([{ transform: 'translateY(-26px) scale(1.5)' }, { transform: 'scale(.93, .9)' }, { transform: 'none' }], { duration: 120 });
  env.animate([{ transform: 'none' }, { transform: 'translateY(2px) scale(.988)' }, { transform: 'none' }], { duration: 120, composite: 'add' });
  scene.querySelector('.sheet-mini').animate([{ transform: 'translateY(-170px)' }, { transform: 'none' }], { duration: 120 });
  for (let i = 0; i < 12; i++) await new Promise((r) => requestAnimationFrame(r));
  if (!scene.classList.contains('warming')) return; // a real send took over
  scene.classList.remove('warming');
  scene.hidden = true;
  scene.innerHTML = '';
}

/**
 * Plays the send animation around `sending` (the promise of the real send).
 * Resolves when the bird has gone; if sending fails, undoes the envelope and rethrows.
 */
export async function playSend({ form, backdrop, scene, courier = 'robin', flyFrom = 'left', to = '', subject = '', sending }) {
  const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const dir = flyFrom === 'right' ? -1 : 1; // the bird flies rightwards when it comes from the left
  scene.classList.remove('warming');
  scene.innerHTML = sceneHTML(courier, to, subject);
  scene.hidden = false;
  const stage = scene.querySelector('.send-stage');
  const env = scene.querySelector('.send-env');
  const flap = scene.querySelector('.flap');
  const sheet = scene.querySelector('.sheet-mini');
  const seal = scene.querySelector('.stamp-seal');
  const bird = scene.querySelector('.send-bird');
  const W = scene.clientWidth;
  const H = scene.clientHeight;
  // Let the scene's pieces (paper textures, the seal picture, the courier) be drawn once
  // before anything moves, so the first frames don't stutter.
  await Promise.all([...new Set([getComputedStyle(seal).backgroundImage])]
    .flatMap((bg) => [...bg.matchAll(/url\("?([^")]+)"?\)/g)].map((m) => { const im = new Image(); im.src = m[1]; return im.decode().catch(() => {}); })));
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
  form.style.willChange = 'transform, opacity';

  // 1. The stationery folds down toward the envelope.
  const fr = form.getBoundingClientRect();
  const sr = scene.getBoundingClientRect();
  const dx = sr.left + W / 2 - (fr.left + fr.width / 2);
  const dy = sr.top + H / 2 - (fr.top + fr.height / 2);
  backdrop.classList.add('sending');
  const foldAway = anim(form, [
    { transform: 'none', opacity: 1 },
    { transform: `translate(${dx}px, ${dy - 60}px) scale(.3) rotate(-3deg)`, opacity: 0 },
  ], { duration: reduce ? 1 : 520, easing: 'cubic-bezier(.5,0,.3,1)' });
  anim(env, [{ transform: 'translateY(30px) scale(.9)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: reduce ? 1 : 380, delay: reduce ? 0 : 160, easing: 'ease-out' });
  await foldAway;
  form.style.willChange = '';

  // 2. The sheet slips into the pocket, the flap closes, the seal is pressed.
  sfx.paper();
  await anim(sheet, [{ transform: 'translateY(-170px)' }, { transform: 'translateY(0)' }], { duration: reduce ? 1 : 520, easing: 'cubic-bezier(.3,.1,.3,1)' });
  flap.classList.remove('behind');
  env.classList.add('closed');
  sfx.fold(0.28);
  await wait(reduce ? 0 : 480);
  // the seal comes down from above, squashes a touch on contact, and settles; the envelope
  // gives a little under it
  sfx.seal(0.2);
  const press = anim(seal, [
    { transform: 'translateY(-26px) scale(1.5)', opacity: 0, offset: 0 },
    { transform: 'translateY(-8px) scale(1.18)', opacity: 1, offset: 0.55 },
    { transform: 'translateY(0) scale(.93, .9)', opacity: 1, offset: 0.78 },
    { transform: 'translateY(0) scale(1)', opacity: 1, offset: 1 },
  ], { duration: reduce ? 1 : 420, easing: 'cubic-bezier(.4,0,.6,1)' });
  if (!reduce) {
    setTimeout(() => env.animate([
      { transform: 'none' }, { transform: 'translateY(2px) scale(.988)' }, { transform: 'none' },
    ], { duration: 220, easing: 'ease-out', composite: 'add' }), 300);
  }
  await press;
  await wait(reduce ? 0 : 260);

  // 3. Has Gmail taken it?
  try {
    await sending;
  } catch (err) {
    await anim(env, [{ opacity: 1 }, { opacity: 0, transform: 'scale(.95)' }], { duration: 220 });
    scene.hidden = true;
    scene.innerHTML = '';
    backdrop.classList.remove('sending');
    form.getAnimations().forEach((a) => a.cancel());
    throw err;
  }

  // 4. No courier: the sealed envelope just slips away into the post.
  if (courier === 'none') {
    sfx.whoosh(0.15);
    await anim(stage, [
      { transform: 'translate(0, 0) scale(1) rotate(0deg)', opacity: 1 },
      { transform: `translate(0, -14px) scale(.92) rotate(${-2 * dir}deg)`, opacity: 1, offset: 0.3 },
      { transform: `translate(${dir * (W / 2 + 260)}px, ${-H * 0.35}px) scale(.45) rotate(${-10 * dir}deg)`, opacity: 0 },
    ], { duration: reduce ? 1 : 760, easing: 'cubic-bezier(.55,0,.7,.4)' });
    scene.hidden = true;
    scene.innerHTML = '';
    backdrop.classList.remove('sending');
    return;
  }

  // 4. The courier swoops in and takes it.
  const s = { eagle: 0.95, dragon: 1.0 }[courier] || 0.8;
  const envScale = 0.42;
  const grab = { x: -50 * dir, y: -36 }; // near the envelope's top corner on the bird's side
  const beak = { x: 64 * s * dir, y: -32 * s };
  const body = { x: grab.x - beak.x, y: grab.y - beak.y };
  const place = (x, y, rot = 0) => `translate(${x - 100}px, ${y - 112}px) rotate(${rot}deg) scale(${s * dir}, ${s})`;

  anim(env, [{ transform: 'none' }, { transform: `scale(${envScale}) rotate(${6 * dir}deg)` }], { duration: reduce ? 1 : 420, easing: 'cubic-bezier(.4,0,.2,1)' });
  bird.style.opacity = 1;
  sfx.wings(courier);
  sfx.call(courier, 0.8);
  await anim(bird, [
    { transform: place(-dir * (W / 2 + 260), -H * 0.48, 22 * dir), offset: 0 },
    { transform: place(-dir * W * 0.24, -H * 0.02, 14 * dir), offset: 0.55 },
    { transform: place(body.x - 34 * dir, body.y - 26, -10 * dir), offset: 0.85 },
    { transform: place(body.x, body.y, -16 * dir), offset: 1 },
  ], { duration: reduce ? 1 : 950, easing: 'cubic-bezier(.3,.6,.4,1)' });

  // 5. Off they go together.
  bird.style.transform = place(body.x, body.y, -16 * dir);
  sfx.wings(courier);
  sfx.whoosh(0.3);
  await anim(stage, [
    { transform: 'translate(0, 0) rotate(0deg)' },
    { transform: `translate(${dir * W * 0.12}px, ${-30}px) rotate(${-6 * dir}deg)`, offset: 0.3 },
    { transform: `translate(${dir * (W / 2 + 380)}px, ${-H * 0.8}px) rotate(${-14 * dir}deg)` },
  ], { duration: reduce ? 1 : 1050, easing: 'cubic-bezier(.5,0,.75,.4)' });

  scene.hidden = true;
  scene.innerHTML = '';
  backdrop.classList.remove('sending');
}
