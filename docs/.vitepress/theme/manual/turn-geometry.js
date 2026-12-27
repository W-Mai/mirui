// The native links stay on the two flat pages. Only the inert overlay needs
// temporary copies, clipped into strips and discarded when the turn settles.
function layer(parent, className) {
  const div = document.createElement('div');
  div.className = className;
  parent.appendChild(div);
  return div;
}

function makeSheet(overlay, front, back, label, index, selected, width, cuts) {
  const sheet = layer(overlay, 'flight');
  const strips = [];
  // Keep the holes on a single rigid strip. Overlap the other strips slightly
  // so fractional pixels don't open seams between adjacent tangents.
  const margin = width * 0.066;
  const step = cuts ? (width - margin) / cuts : 0;
  for (let i = 0; i <= cuts; i++) {
    const segment = layer(sheet, i === 0 ? 'segment hinge' : 'segment');
    const x = i === 0 ? 0 : margin + (i - 1) * step;
    const span = i === 0 ? margin : step;
    const outer = i === cuts;
    const size = span + (outer ? width * 0.11 : 1.55);
    if (cuts) segment.style.width = size + 'px';

    function side(page, reverse) {
      const skin = layer(segment, reverse ? 'skin reverse' : 'skin');
      const print = layer(skin, 'sliceInk');
      const copy = page.cloneNode(true);
      copy.hidden = false;
      print.appendChild(copy);
      if (cuts) {
        print.style.width = width + 'px';
        print.style.left = (reverse ? x + size - width : -x) + 'px';
        if (outer) {
          const tab = layer(print, reverse ? 'slip backward' : selected ? 'slip on' : 'slip');
          tab.style.setProperty('--i', index);
          tab.textContent = label;
        }
      }
      return skin;
    }

    strips.push({ segment, front: side(front, false), back: side(back, true), x, span });
  }
  return { sheet, strips, wire: layer(sheet, 'railMask') };
}

// Each sheet reveals only the steel arc from the spine to its own moving
// holes. The rest of the sheet and any sheets turning above it occlude it.
// Distances use the viewBox coordinates of the matching wire and punch SVGs.
export function wireProjection(cos, sin, mobile) {
  const radius = mobile ? 37.95 : 23;
  const half = mobile ? 70 : 40;
  const perspective = mobile ? 4800 : 4130;
  const reach = (Math.abs(cos) * radius) / (1 - (radius * sin) / perspective);
  const projectedScale = reach / 23;
  const percent = (extra) => 50 + (50 * (reach + extra * projectedScale)) / half;
  const from = percent(4.8 - 8.7 * sin);
  const to = percent(8.2 - 3.5 * sin);
  const axis = mobile ? (cos >= 0 ? 'bottom' : 'top') : cos >= 0 ? 'right' : 'left';
  return { axis, from, to };
}

function projectWire(wire, cos, sin, mobile) {
  const { axis, from, to } = wireProjection(cos, sin, mobile);
  wire.style.maskImage = `linear-gradient(to ${axis},transparent 50%,#000 50%,#000 ${from}%,transparent ${to}%)`;
}

function showSide(strip, front) {
  if (strip.visible === front) return;
  strip.visible = front;
  strip.front.style.visibility = front ? 'visible' : 'hidden';
  strip.back.style.visibility = front ? 'hidden' : 'visible';
}

function curlSheet(leaf, width, progress, lift) {
  const distance = width * 7;
  let x = 0,
    y = 0,
    z = 0;
  for (const strip of leaf.strips) {
    const hinge = strip.x === 0;
    const u = hinge ? 0 : (strip.x + strip.span / 2) / width;
    const angle = progress * Math.PI + 0.94 * lift * (0.58 - u);
    const cos = Math.cos(angle),
      sin = Math.sin(angle);
    const slope = hinge ? -(3.7 / 23) * sin : -0.0132 * lift * (1.35 - u);
    if (hinge) projectWire(leaf.wire, cos, sin, false);
    showSide(strip, cos * (distance - z) + x * sin >= 0);
    strip.segment.style.transform = `perspective(${distance}px) matrix3d(${cos},${slope},${sin},0, 0,1,0,0, ${-sin},0,${cos},0, ${x},${y},${z},1)`;
    x += cos * strip.span;
    y += slope * strip.span;
    z += sin * strip.span;
  }
  return x / (1 - z / distance) / width;
}

function flipVertical(leaf, progress, lift, height, spine) {
  const cos = Math.cos(progress * Math.PI);
  const strip = leaf.strips[0];
  leaf.sheet.style.height = (progress < 0.5 ? height - spine : spine) + 'px';
  strip.segment.style.transform = `rotateX(${180 * progress}deg)`;
  projectWire(leaf.wire, cos, lift, true);
  showSide(strip, cos > 0);
}

function shade(shadow, extent, lift) {
  shadow.style.width = Math.min(50, extent * 50 + 14 * lift) + '%';
  shadow.style.opacity = lift * 0.3;
}

export function createTurn({ overlay, pair, tabs, from, to, mobile, byHand }) {
  const forward = to > from;
  const count = Math.abs(to - from);
  const interval = mobile ? 0.135 : 0.205;
  const duration = (mobile ? 580 : 760) * (1 + interval * (count - 1)) * (count > 1 ? 0.88 : 1);
  const cuts = mobile ? 0 : count === 1 ? 12 : count <= 3 ? 7 : 5;
  const rect = pair.getBoundingClientRect();
  const width = rect.width / 2;
  const height = rect.height;
  const left = pair.querySelectorAll('.cover,.verso');
  const right = pair.querySelectorAll('.folio');
  let spine, targetHeight;
  if (mobile) {
    spine = pair
      .querySelector('.cover:not([hidden]),.verso:not([hidden])')
      .getBoundingClientRect().height;
    // Mobile chapter lists have different numbers of rows.
    const wasHidden = right[to].hidden;
    right[to].hidden = false;
    targetHeight = spine + right[to].getBoundingClientRect().height;
    right[to].hidden = wasHidden;
  }
  const outgoing = layer(overlay, 'falls leftSide');
  const incoming = layer(overlay, 'falls rightSide');
  const sheets = [];
  for (let j = 0; j < count; j++) {
    const i = forward ? from + j : from - j - 1;
    sheets.push(makeSheet(overlay, right[i], left[i + 1], tabs[i].tab, i, i === from, width, cuts));
  }

  function draw(time) {
    if (mobile) pair.style.height = height + (targetHeight - height) * time + 'px';
    let edgeL = 0,
      edgeR = 0,
      shadeL = 0,
      shadeR = 0;
    for (let j = 0; j < count; j++) {
      const leaf = sheets[j];
      const t = Math.min(1, Math.max(0, time * (1 + interval * (count - 1)) - j * interval));
      const eased = byHand ? t : t * t * (3 - 2 * t);
      const progress = forward ? eased : 1 - eased;
      const lift = Math.sin(Math.PI * progress);
      if (leaf.pose === progress && (t === 0 || t === 1)) continue;
      leaf.pose = progress;
      leaf.sheet.style.zIndex = 5 + Math.round(1800 * lift) + (t < 0.5 ? count - j : j + 1);
      leaf.sheet.style.setProperty('--shine', lift.toFixed(3));
      if (mobile) {
        flipVertical(leaf, progress, lift, forward ? height : targetHeight, spine);
        continue;
      }
      const edge = curlSheet(leaf, width, progress, lift);
      if (edge > 0) {
        edgeR = Math.max(edgeR, edge);
        shadeR = Math.max(shadeR, lift);
      } else {
        edgeL = Math.max(edgeL, -edge);
        shadeL = Math.max(shadeL, lift);
      }
    }
    shade(outgoing, edgeL, shadeL);
    shade(incoming, edgeR, shadeR);
  }

  return { draw, duration, width };
}
