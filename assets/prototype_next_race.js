// PROTOTYPE, throw away. Not for main.
// Question: how should players get a new race mission without losing their Grand Prix mission?
// Three variants of the co-op page, switchable via ?variant=, on the existing /{seed}/coop route.
//   A  Beside the heading: today's page, with a small button next to the race mission
//   B  Race first: the race mission and "Next race" take over, the Grand Prix is a strip on top
//   C  Scorecard: every race in one list, and marking one done or failed draws the next
// All state is in the address: ?variant=B&race=2&marks=wl. Every step loads the page again, so
// app.js fits and folds each draw as usual. The order of races is made up here, not in draw.rs.
// The first-visit secret is skipped. Runs before app.js, which is deferred.
(() => {
  const params = new URLSearchParams(location.search);
  const variant = params.get('variant');
  const names = { A: 'Beside the heading', B: 'Race first', C: 'Scorecard' };
  if (!names[variant]) return;

  // Seeds known to bring a race mission. Most draws do not.
  const SEEDS = window.PROTOTYPE_SEEDS;
  const $ = (s) => document.querySelector(s);
  const el = (html) => { const t = document.createElement('template'); t.innerHTML = html.trim(); return t.content.firstChild; };
  const race = Math.max(1, Number(params.get('race')) || 1);
  const marks = (params.get('marks') ?? '').slice(0, race - 1).padEnd(race - 1, '-');

  function go(changes, path = location.pathname) {
    const next = new URLSearchParams({ variant, race, marks, ...changes });
    location.href = `${path}?${next}`;
  }
  const nextRace = (mark = '-') => {
    sessionStorage.setItem('prototypeSpin', '1');
    go({ race: race + 1, marks: marks + mark });
  };
  const newGrandPrix = () => {
    const at = SEEDS.indexOf(location.pathname.split('/')[1]);
    go({ race: 1, marks: '' }, `/${SEEDS[(at + 1) % SEEDS.length]}/coop`);
  };

  sessionStorage.setItem('revealed /draw/coop', '1');
  document.body.classList.add('prototype', `variant-${variant}`);
  document.head.append(el(`<style>
    .prototype { --action-gap: 62px; }
    #switcher { position: fixed; z-index: 9; bottom: 8px; left: 50%; transform: translateX(-50%); display: flex; align-items: center; white-space: nowrap;
      background: #ff2fd0; color: #000; border-radius: 99px; font: 700 14px/1 var(--text); box-shadow: 0 2px 10px #0008; }
    #switcher button { all: unset; cursor: pointer; padding: 11px 16px; font-size: 18px; }
    .prototype .big { all: unset; cursor: pointer; text-align: center; }

    .variant-A .race-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding-block: 10px 4px; }
    .variant-A .race-head button { font: 900 23px/1 var(--display); min-height: 44px; padding: 0 18px; border: 0; border-radius: 99px; background: var(--ink); color: var(--paper); cursor: pointer; }

    .variant-B .strip { background: var(--secret); color: #fff; }
    .variant-B .strip summary { cursor: pointer; padding: 12px var(--gutter); font: 800 25px/1 var(--display); list-style: none; display: flex; justify-content: space-between; gap: 12px; }
    .variant-B .strip summary small { font: 700 15px/25px var(--text); text-decoration: underline; text-underline-offset: 3px; white-space: nowrap; }
    .variant-B .strip .body { display: grid; gap: 10px; padding: 0 var(--gutter) 16px; }
    .variant-B .strip .body .more { display: none; }
    .variant-B .strip .new { all: unset; cursor: pointer; font-weight: 700; text-decoration: underline; text-underline-offset: 3px; padding: 8px 0; }
    .variant-B .race-number { font: 900 clamp(60px, 19vw, 100px)/.9 var(--display); padding: 16px var(--gutter) 6px; max-width: 900px; margin: auto; }
    .variant-B .race-number small { font: inherit; color: var(--quiet); }

    .variant-C .gp { padding: 12px var(--gutter) 10px; max-width: 900px; margin: auto; }
    .variant-C .gp b { display: block; font: 900 44px/.9 var(--display); padding-bottom: 6px; }
    .variant-C .gp ul { padding-left: 1.1em; font-size: 15px; }
    .variant-C .card { list-style: none; padding: 0; max-width: 900px; margin: auto; }
    .variant-C .row { display: grid; grid-template-columns: 34px 1fr auto; align-items: baseline; padding: 11px var(--gutter); border-top: 2px solid var(--secret); font: 800 29px/1 var(--display); color: var(--quiet); }
    .variant-C .row b { font: 700 15px/1 var(--text); }
    .variant-C .row.w { color: var(--ink); }
    .variant-C .row.l span { text-decoration: line-through; text-decoration-thickness: 3px; }
    .variant-C .row.l b { color: var(--problem); }
    .variant-C .card .mission.open { margin: 0; }
    .variant-C .card .mission.open .name { font-family: var(--display); }
    .variant-C .verdict { background: var(--coop); color: #fff; padding: 16px var(--gutter) 20px; font-size: 19px; }
    .variant-C .verdict strong { display: block; font: 900 clamp(60px, 19vw, 100px)/.9 var(--display); padding-bottom: 8px; }
    .variant-C .marking { display: grid; grid-template-columns: 1fr 1fr; gap: 6px; background: none; place-items: stretch; box-shadow: none; }
    .variant-C .marking button { border: 0; border-radius: 99px; background: var(--ink); color: var(--paper); font: inherit; cursor: pointer; box-shadow: 0 0 0 5px var(--paper); }
    .variant-C .marking button:first-child { background: var(--paper); color: var(--ink); border: 3px solid var(--ink); }
  </style>`));

  // --- The race missions of this Grand Prix, in order, with the real draw first ---

  const section = $('section[data-secret]');
  const oldButton = $('#draw');
  if (section) {
    const wall = section.querySelector('.wall');
    const cards = [...wall.querySelectorAll('.mission')];
    const first = cards.find((c) => c.matches('.drawn'));
    let n = [...location.pathname].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
    const random = () => { n = (n * 1664525 + 1013904223) >>> 0; return n / 2 ** 32; };
    const others = cards.filter((c) => c !== first).map((c) => [random(), c]).sort((a, b) => a[0] - b[0]).map(([, c]) => c);
    const order = [first, ...others];
    const card = order[(race - 1) % order.length];
    first.classList.remove('open', 'drawn');
    first.querySelector('.name').setAttribute('aria-expanded', false);
    card.classList.add('open', 'drawn');
    card.querySelector('.name').setAttribute('aria-expanded', true);

    const gp = $('main > .wall .drawn');
    const gpName = gp.querySelector('.name').textContent;
    const mimicry = gpName === 'Mimicry';
    const total = mimicry ? 2 : 4;
    const title = (c) => c.querySelector('.name').textContent;

    ({ A: variantA, B: variantB, C: variantC })[variant]();
    if (sessionStorage.getItem('prototypeSpin')) spin();
    sessionStorage.removeItem('prototypeSpin');

    function variantA() {
      const head = el(`<h2 class="race-head"><span>Race ${race}</span><button type="button">Next race</button></h2>`);
      section.querySelector('h2').replaceWith(head);
      head.querySelector('button').onclick = () => nextRace();
      takeOver(oldButton, 'Draw again', newGrandPrix);
    }

    function variantB() {
      const strip = el(`<details class="strip"><summary>${gpName}<small>Grand Prix rules</small></summary></details>`);
      strip.append(gp.querySelector('.body'));
      const fresh = el('<button class="new" type="button">Draw a new Grand Prix mission</button>');
      fresh.onclick = newGrandPrix;
      strip.querySelector('.body').append(fresh);
      const last = race >= total;
      const hero = el('<div class="wall"></div>');
      hero.append(card);
      $('main').replaceChildren(strip, el(`<h1 class="race-number">Race ${race} <small>of ${total}</small></h1>`), hero, wall);
      takeOver(oldButton, last ? 'New Grand Prix' : 'Next race', last ? newGrandPrix : () => nextRace());
    }

    function variantC() {
      const over = race > total;
      const rules = gp.querySelector('.body');
      const top = el(`<div class="gp"><b>${gpName}</b></div>`);
      top.append(rules.querySelector('p'), ...[rules.querySelector('ul')].filter(Boolean));
      const list = el('<div class="card"></div>');
      for (let i = 1; i <= total; i++) {
        const mark = marks[i - 1];
        if (i === race) list.append(card);
        else if (i < race) list.append(el(`<div class="row ${mark}"><i>${i}</i><span>${title(order[i - 1])}</span><b>${{ w: 'Done', l: 'Failed' }[mark] ?? 'Not marked'}</b></div>`));
        else list.append(el(`<div class="row"><i>${i}</i><span>Drawn after race ${i - 1}</span></div>`));
      }
      $('main').replaceChildren(top, list);
      // app.js only fits the page if it finds this button.
      oldButton.classList.remove('action');
      oldButton.hidden = true;

      if (over) {
        card.classList.remove('open', 'drawn');
        const failed = [...marks.slice(0, total)].filter((m) => m === 'l').length;
        const lost = mimicry ? failed > total / 2 : failed >= total / 2;
        const more = mimicry && !lost ? ' Two players must still finish with the exact same score.' : '';
        top.after(el(`<div class="verdict"><strong>${lost ? 'You lose' : mimicry ? 'Still in it' : 'You win'}</strong>${failed} of ${total} race missions failed.${more}</div>`));
        const again = el('<button class="action" type="button">New Grand Prix</button>');
        again.onclick = newGrandPrix;
        document.body.append(again);
        return;
      }
      const bar = el('<div class="action marking"><button type="button">Failed</button><button type="button">Done</button></div>');
      bar.children[0].onclick = () => nextRace('l');
      bar.children[1].onclick = () => nextRace('w');
      document.body.append(bar);
    }

    // Capture, so app.js never hears the tap.
    function takeOver(button, label, action) {
      button.textContent = label;
      document.addEventListener('click', (e) => {
        if (!e.target.closest('#draw')) return;
        e.stopImmediatePropagation();
        action();
      }, true);
    }

    // Only the race mission spins: the Grand Prix mission has not changed.
    async function spin() {
      if (!card.matches('.drawn') || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
      // Let app.js measure the real name first.
      await document.fonts.ready;
      await new Promise((r) => setTimeout(r, 80));
      const name = card.querySelector('.name');
      const real = name.textContent;
      for (let i = 0; i < 12; i++) {
        name.textContent = title(others[i % others.length] === card ? first : others[i % others.length]);
        await new Promise((r) => setTimeout(r, 65));
      }
      name.textContent = real;
    }
  }

  // --- The switcher ---

  const keys = Object.keys(names);
  const cycle = (by) => go({ variant: keys[(keys.indexOf(variant) + by + keys.length) % keys.length] });
  const bar = el(`<div id="switcher"><button aria-label="Previous variant">←</button><span>${variant} (${names[variant]})</span><button aria-label="Next variant">→</button></div>`);
  bar.firstChild.onclick = () => cycle(-1);
  bar.lastChild.onclick = () => cycle(1);
  document.body.append(bar);
  addEventListener('keydown', (e) => {
    if (e.target.closest?.('input, textarea, [contenteditable]')) return;
    if (e.key === 'ArrowLeft') cycle(-1);
    if (e.key === 'ArrowRight') cycle(1);
  });
})();
