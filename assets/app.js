const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => [...document.querySelectorAll(selector)];

// --- Missions ---

// Keep every drawn mission above the button. The order of names means nothing to players, so
// only as many as there is room for go above and between the drawn ones; the rest follow.
function fitDrawn() {
  const drawn = $$('.mission.drawn');
  const action = $('.action');
  if (!drawn.length || !action) return true;

  const last = drawn.at(-1);
  const lastWall = last.parentElement;
  const rest = $('#rest');
  const fits = () => last.getBoundingClientRect().bottom + scrollY <= action.getBoundingClientRect().top - 8;

  // Clear out every name ahead of the last drawn mission, remembering where it stood.
  const missions = $$('.mission');
  const groups = [];
  for (const m of missions.slice(0, missions.indexOf(last))) {
    if (drawn.includes(m)) continue;
    const wall = m.parentElement;
    const before = drawn.find((d) => d.parentElement === wall && missions.indexOf(d) > missions.indexOf(m)) ?? null;
    let group = groups.find((g) => g.wall === wall && g.before === before);
    if (!group) {
      group = { wall, before, overflow: wall === lastWall ? wall : rest.querySelector('.wall'), names: [] };
      groups.push(group);
    }
    group.names.push(m);
  }
  for (const g of groups) g.overflow.append(...g.names);

  // Still too tall with no names at all: tighten up, then fold away the longest rules.
  if (!fits()) document.body.classList.add('tight');
  const rules = (m) => m.querySelector('ul')?.offsetHeight ?? 0;
  for (const m of [...drawn].sort((a, b) => rules(b) - rules(a))) {
    if (fits()) break;
    if (rules(m)) m.classList.add('folded');
  }

  // Hand names back, one per group in turn, while there is still room.
  let open = groups;
  while (open.length) {
    open = open.filter((g) => {
      const name = g.names.shift();
      if (!name) return false;
      const next = name.nextSibling;
      g.wall.insertBefore(name, g.before);
      if (fits()) return true;
      g.overflow.insertBefore(name, next);
      return false;
    });
  }
  if (rest) rest.hidden = !rest.querySelector('.mission');
  return fits();
}

function setOpen(mission, open) {
  mission.classList.toggle('open', open);
  mission.querySelector('.name').setAttribute('aria-expanded', open);
}

// Run a highlight over the names, then land on the drawn ones.
function animateDraw() {
  const missions = $$('.mission');
  const drawn = $$('.mission.drawn');
  drawn.forEach((m) => setOpen(m, false));
  let hops = 12;
  const timer = setInterval(() => {
    missions.forEach((m) => m.classList.remove('flash'));
    if (hops-- === 0) {
      clearInterval(timer);
      drawn.forEach((m) => setOpen(m, true));
      return;
    }
    drawn.forEach(() => missions[Math.floor(Math.random() * missions.length)].classList.add('flash'));
  }, 65);
}

// Item checklists: tap to tick. Kept for this tab, so a reload mid Grand Prix loses nothing.
function startChecklist(list) {
  const items = [...list.querySelectorAll('button')];
  const mission = list.closest('.mission').querySelector('.name').textContent;
  const key = `ticked ${location.pathname} ${mission}`;
  const ticked = () => items.filter((i) => i.getAttribute('aria-pressed') === 'true');
  const count = () => { list.nextElementSibling.querySelector('b').textContent = ticked().length; };

  const saved = JSON.parse(sessionStorage.getItem(key) ?? '[]');
  items.forEach((i) => i.setAttribute('aria-pressed', saved.includes(i.ariaLabel)));
  count();
  list.addEventListener('click', (e) => {
    const item = e.target.closest('button');
    if (!item) return;
    item.setAttribute('aria-pressed', item.getAttribute('aria-pressed') !== 'true');
    sessionStorage.setItem(key, JSON.stringify(ticked().map((i) => i.ariaLabel)));
    count();
  });
}

function startMissions() {
  $$('.checklist').forEach(startChecklist);
  const justDrew = sessionStorage.getItem('justDrew');
  sessionStorage.removeItem('justDrew');

  // Sizes are only right once the fonts are in. Don't wait forever on a bad connection.
  document.body.classList.add('waiting');
  const timeout = new Promise((resolve) => setTimeout(resolve, 1200));
  Promise.race([document.fonts.ready, timeout]).then(() => {
    if ($('#draw')) {
      fitDrawn();
      if (justDrew && !matchMedia('(prefers-reduced-motion: reduce)').matches) animateDraw();
    } else if ($('body.all')) {
      $('.mission.drawn')?.scrollIntoView({ block: 'center' });
    }
    document.body.classList.remove('waiting');
  });

  document.addEventListener('click', (e) => {
    const mission = e.target.closest('.mission');
    if (e.target.matches('.name')) setOpen(mission, !mission.classList.contains('open'));
    if (e.target.matches('.more')) mission.classList.remove('folded');
  });
}

if ($('.mission')) startMissions();

$('#draw')?.addEventListener('click', () => {
  sessionStorage.setItem('justDrew', '1');
  const mode = location.pathname.split('/')[2];
  location.href = `/${Math.floor(Math.random() * 1e6)}/${mode}`;
});

// --- Traitor lobby ---

const live = $('#live');
if (live) {
  let events;
  const connect = () => {
    events = new EventSource(live.dataset.src);
    events.addEventListener('lobby', (e) => { live.innerHTML = e.data; });
    // The game started, the lobby is gone, or this player joined or was kicked: a different
    // page applies now. Not location.reload(), which would send a submitted name again.
    events.addEventListener('reload', () => {
      events.close();
      location.replace($('#copy').dataset.path);
    });
    // Browsers reconnect after a dropped connection, but give up on an error status, such as
    // the proxy's 502 while the server restarts.
    events.addEventListener('error', () => {
      if (events.readyState === EventSource.CLOSED) setTimeout(connect, 3000);
    });
  };
  connect();

  // Browsers may keep a page for the back button with its live connection still open.
  // Close it on the way out, and start afresh on return.
  addEventListener('pagehide', () => events.close());
  addEventListener('pageshow', (e) => { if (e.persisted) location.reload(); });
}

const copy = $('#copy');
if (copy) {
  const link = location.origin + copy.dataset.path;
  copy.textContent = link;
  copy.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(link);
      copy.textContent = 'Copied';
      setTimeout(() => { copy.textContent = link; }, 1200);
    } catch {
      // No clipboard without https: the link is selected instead, ready to copy.
      getSelection().selectAllChildren(copy);
    }
  });
}

// --- Traitor role: only visible while the button is held ---

const reveal = $('#reveal');
if (reveal) {
  const show = (on) => $('#role').classList.toggle('shown', on);
  reveal.addEventListener('pointerdown', () => show(true));
  for (const type of ['pointerup', 'pointercancel', 'pointerleave', 'blur', 'keyup']) {
    reveal.addEventListener(type, () => show(false));
  }
  reveal.addEventListener('keydown', (e) => { if (e.key === ' ' || e.key === 'Enter') show(true); });
  reveal.addEventListener('contextmenu', (e) => e.preventDefault());
}
