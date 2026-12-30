const $ = (selector) => document.querySelector(selector);
const $$ = (selector) => [...document.querySelectorAll(selector)];

// --- Light and dark ---

const root = document.documentElement;
const themeButton = $('#theme');
// Only the home page has the button.
const showTheme = () => themeButton?.setAttribute('aria-pressed', root.classList.contains('light'));
const saveTheme = (theme) => { document.cookie = `theme=${theme}; path=/; max-age=31536000; samesite=lax`; };
showTheme();
// Safari drops cookies set by a script after a week, so every visit renews it.
if (chosenTheme()) saveTheme(chosenTheme());
themeButton?.addEventListener('click', () => {
  const light = root.classList.toggle('light');
  showTheme();
  saveTheme(light ? 'light' : 'dark');
});
// The theme may change on the device, in another tab, or while this page is kept for the back button.
const syncTheme = () => { applyTheme(); showTheme(); };
deviceLight.addEventListener('change', syncTheme);
document.addEventListener('visibilitychange', () => { if (!document.hidden) syncTheme(); });
addEventListener('pageshow', (e) => { if (e.persisted) syncTheme(); });

// --- Getting around ---

// Kept for this tab: `last` is what the home page offers to carry on with, and `lobby` is where
// Traitor leads from the other modes.
const carryOnWith = (mode, what, href = location.pathname + location.search) => {
  sessionStorage.setItem('last', JSON.stringify({ href, mode, what }));
};
const lastPlayed = () => JSON.parse(sessionStorage.getItem('last'));

function rememberLobby() {
  // Not the whole path: being refused leaves the player at an address below the lobby's own.
  const here = location.pathname.split('/').slice(0, 3).join('/');
  if ($('#role, #live[data-src$="joined=true"]')) {
    sessionStorage.setItem('lobby', here);
    carryOnWith('Traitor', `Lobby ${here.split('/').pop()}`, here);
    return;
  }
  // A notice at such an address says why, not whether this player is still in the lobby.
  if (location.pathname !== here && !$('#live')) return;
  // The lobby is gone, or this player is no longer in it.
  if (sessionStorage.getItem('lobby') === here) sessionStorage.removeItem('lobby');
  if (lastPlayed()?.href.split('?')[0] === here) sessionStorage.removeItem('last');
}
if (document.body.matches('.traitor')) rememberLobby();

// Asking for a mode is asking for its draw, so the first one is revealed on arrival. A link from
// the home page always makes a new draw. The others keep the seed, to find the same draw again.
for (const link of $$('a[data-draw]')) {
  link.addEventListener('click', (e) => {
    // Opened in another tab, which has a session of its own.
    if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    const { draw } = link.dataset;
    const isNew = link.getAttribute('href') === draw;
    if (isNew || !sessionStorage.getItem(`revealed ${draw}`)) sessionStorage.setItem('justDrew', '1');
    sessionStorage.setItem(`revealed ${draw}`, '1');
  });
}

function showWaysBack() {
  const last = lastPlayed();
  const resume = $('#resume');
  if (resume) {
    resume.hidden = !last;
    if (last) {
      resume.href = last.href;
      resume.querySelector('strong').textContent = last.mode;
      resume.querySelector('span').textContent = last.what;
    }
  }
  // Co-op leads back to the race that was last shown, which only pages about a race know.
  const coop = $('.modes .coop-mode');
  if (coop) {
    const race = `race ${coop.pathname}`;
    if (coop.search && document.body.matches('.coop, .traitor')) sessionStorage.setItem(race, coop.search);
    else coop.search = sessionStorage.getItem(race) ?? '';
  }
  // Within Traitor, it is the way to open another lobby.
  const traitor = $('.modes .traitor-mode:not([aria-current])');
  if (traitor) traitor.href = sessionStorage.getItem('lobby') ?? '/traitor/create';
}
showWaysBack();
addEventListener('pageshow', (e) => { if (e.persisted) showWaysBack(); });

// --- Missions ---

function setOpen(mission, open) {
  mission.classList.toggle('open', open);
  mission.querySelector('.name')?.setAttribute('aria-expanded', open);
}

// Item checklists: tap to tick. Kept for this tab, so a reload mid Grand Prix loses nothing.
function startChecklist(list) {
  const items = [...list.querySelectorAll('button')];
  const mission = list.closest('.mission, .strip');
  const number = [...mission.querySelectorAll('.checklist')].indexOf(list);
  const key = `ticked ${location.pathname} ${mission.querySelector('.name, summary b').textContent} ${number}`;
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

// Sizes are only right once the fonts are in. Don't wait forever on a bad connection.
const fontsReady = Promise.race([
  document.fonts.ready,
  new Promise((resolve) => setTimeout(resolve, 1200)),
]);

// Hides the page until its sizes are right. Resolves in the moment it is shown.
function showWhenReady() {
  document.body.classList.add('waiting');
  return fontsReady.then(() => document.body.classList.remove('waiting'));
}

function startMissions() {
  $$('.checklist').forEach(startChecklist);

  document.addEventListener('click', (e) => {
    const mission = e.target.closest('.mission');
    if (e.target.matches('.name')) setOpen(mission, !mission.classList.contains('open'));
    if (e.target.matches('.more')) mission.classList.remove('folded');
  });
}

// --- The draw: secret on a first visit, then the reveal ---

// The first visit to each kind of draw in a session keeps it secret until the player asks for it.
// That reveals the draw of this very link, so a shared link still shows everyone the same.
//
// A button with the id `draw` is all it takes: the page stays hidden until the draw is ready to
// be fitted and animated. The page states the rest. The button's data-draw is the address of a
// fresh draw of the same kind, and its data-first is what it says before the reveal. It leads to a
// fresh draw, unless its data-next says otherwise. Whatever is drawn has the class `drawn`.
// Anything else to hide until the reveal is marked data-secret, and anything that is gone after it
// data-until-reveal.
function startDraw(button) {
  const ready = showWhenReady();
  const { draw, next = draw, first } = button.dataset;
  const revealedBefore = `revealed ${draw}`;
  const again = button.textContent;
  let state = sessionStorage.getItem(revealedBefore) ? 'shown' : 'secret';
  const justDrew = sessionStorage.getItem('justDrew');
  sessionStorage.removeItem('justDrew');

  if (state === 'secret') {
    document.body.classList.add('secret');
    $$('.drawn').forEach((d) => setOpen(d, false));
    button.textContent = first;
  } else {
    leaveSecret();
    ready.then(() => {
      fitDrawn();
      if (justDrew) animateDraw();
    });
  }

  button.addEventListener('click', () => {
    if (state === 'secret') reveal();
    // An eager second tap must not skip past the reveal.
    else if (state === 'shown') drawAgain();
  });

  function leaveSecret() {
    document.body.classList.remove('secret');
    $$('[data-until-reveal]').forEach((part) => part.remove());
    rememberDraw();
  }

  function rememberDraw() {
    const names = $$('.strip summary b, .mission.drawn .name, .parts .drawn figcaption').map((name) => name.textContent);
    carryOnWith($('.modes [aria-current]').textContent, names.join(', '));
  }

  function drawAgain() {
    sessionStorage.setItem('justDrew', '1');
    location.href = next;
  }

  // The order matters: names can only be fitted around cards that are open, visible and in
  // their final font.
  async function reveal() {
    state = 'revealing';
    sessionStorage.setItem(revealedBefore, '1');
    await ready;
    $$('.mission.open').forEach((m) => setOpen(m, false));
    $$('.drawn').forEach((d) => setOpen(d, true));
    leaveSecret();
    fitDrawn();
    scrollTo(0, 0);
    await animateDraw();
    button.textContent = again;
    state = 'shown';
  }

  // Keep every drawn mission above the button. The order of names means nothing to players, so
  // only as many as there is room for go above and between the drawn ones; the rest follow.
  function fitDrawn() {
    const drawn = $$('.mission.drawn');
    const action = $('.action');
    if (!drawn.length || !action) return true;

    const last = drawn.at(-1);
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
        group = { wall, before, names: [] };
        groups.push(group);
      }
      group.names.push(m);
    }
    for (const g of groups) g.wall.append(...g.names);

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
        g.wall.insertBefore(name, next);
        return false;
      });
    }
    return fits();
  }

  // Run a highlight over the options, then land on the drawn ones.
  function spin(options, hops) {
    const drawn = options.filter((o) => o.matches('.drawn'));
    drawn.forEach((o) => setOpen(o, false));
    return new Promise((resolve) => {
      const timer = setInterval(() => {
        options.forEach((o) => o.classList.remove('flash'));
        if (hops-- === 0) {
          clearInterval(timer);
          drawn.forEach((o) => setOpen(o, true));
          resolve();
          return;
        }
        drawn.forEach(() => options[Math.floor(Math.random() * options.length)].classList.add('flash'));
      }, 65);
    });
  }

  // Missions land together. The parts of a loadout land one after another, like a slot machine.
  async function animateDraw() {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const reels = $('.parts') ? $$('.parts').map((wall) => [...wall.children]) : [$$('.mission')];
    await Promise.all(reels.map((options, i) => spin(options, 12 + i * 5)));
  }
}

if ($('.mission')) startMissions();
if ($('#draw')) startDraw($('#draw'));
// Without a draw, the names would still jump when the fonts come in.
else if ($('.mission')) showWhenReady();

// --- Traitor lobby ---

// The browser's half of src/lobby_page.rs, which sends the events and explains them.
function followLobby(live) {
  let events;
  const connect = () => {
    events?.close();
    events = new EventSource(live.dataset.src);
    events.addEventListener('lobby', (e) => { live.innerHTML = e.data; });
    // The game started or went on to the next race, the lobby is gone, or this player joined or
    // was kicked. Not location.reload(), which would send a submitted name again.
    events.addEventListener('reload', (e) => {
      events.close();
      location.replace(e.data);
    });
    // The lobby is gone, but players still need the role and mission on this page.
    events.addEventListener('gone', () => {
      events.close();
      $('#next-race')?.remove();
    });
    // Browsers reconnect after a dropped connection, but give up on an error status, such as
    // the proxy's 502 while the server restarts.
    events.addEventListener('error', () => {
      if (events.readyState === EventSource.CLOSED) setTimeout(connect, 3000);
    });
  };
  connect();

  // Browsers may keep a page for the back button with its live connection still open.
  // Close it on the way out. On return, the first event brings the page up to date.
  addEventListener('pagehide', () => events.close());
  addEventListener('pageshow', (e) => { if (e.persisted) connect(); });
}

if ($('#live')) followLobby($('#live'));

// Not sent as a form: that would cancel a reload that is on its way, or take the role off the
// screen when something goes wrong.
$('#next-race')?.addEventListener('submit', async (e) => {
  e.preventDefault();
  const form = e.currentTarget;
  // Without a connection nothing happens, and the owner can tap again.
  const answer = await fetch(form.action, { method: 'POST' }).catch(() => null);
  if (answer?.status === 404) form.remove();
});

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
