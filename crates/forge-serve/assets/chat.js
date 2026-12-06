/* Chat de l'application exportée : même fonctions que le chat de connaissance d'AgentForge.
   Une seule page pour l'application autonome (/) et l'iframe du widget (/embed). Aucune dépendance. */
(function () {
  'use strict';
  const embed = location.pathname === '/embed';
  const root = document.getElementById('app');
  if (embed) root.classList.add('embed');
  const NL = '\n';
  const MAX_CONVS = 40;

  // ---------------------------------------------------------------- clé et accès
  // La clé du widget arrive dans le fragment d'URL (jamais envoyée au serveur), puis reste pour la session.
  const hashKey = new URLSearchParams(location.hash.slice(1)).get('k');
  if (hashKey) { sessionStorage.setItem('agentforge.widgetKey', hashKey); history.replaceState(null, '', location.pathname); }
  function authHeaders() {
    const h = { 'Content-Type': 'application/json' };
    const w = sessionStorage.getItem('agentforge.widgetKey'), k = sessionStorage.getItem('agentforge.key');
    if (w) h['X-Widget-Key'] = w;
    if (k) h['X-API-Key'] = k;
    return h;
  }
  async function api(path, options) {
    options = Object.assign({}, options);
    options.headers = authHeaders();
    let res = await fetch(path, options);
    if (res.status === 401 && !embed) {
      const key = window.prompt("Cette application est protégée. Clé d'API :");
      if (key) { sessionStorage.setItem('agentforge.key', key.trim()); options.headers = authHeaders(); res = await fetch(path, options); }
    }
    return res;
  }
  async function errorOf(res) {
    try { const j = await res.json(); return j.error || 'Erreur ' + res.status; } catch (e) { return 'Erreur ' + res.status; }
  }

  // ---------------------------------------------------------------- état
  const store = {
    load(k, d) { try { const v = localStorage.getItem('agentforge.' + k); return v ? JSON.parse(v) : d; } catch (e) { return d; } },
    save(k, v) { try { localStorage.setItem('agentforge.' + k, JSON.stringify(v)); } catch (e) { /* stockage plein ou refusé */ } },
  };
  let info = {}, agents = [], files = [], busy = false, abort = null;
  let convs = store.load(embed ? 'convs.embed' : 'convs', []);
  let cur = null;                         // conversation ouverte
  let selFiles = [], selKbs = [], wide = false, rerank = false;
  const el = {};

  const uid = () => Date.now().toString(36) + Math.random().toString(36).slice(2, 7);
  const agentOf = (id) => agents.find((a) => a.id === id);
  function newConv() { cur = { id: uid(), title: '', agent: cur ? cur.agent : info.default_agent || (agents[0] && agents[0].id), msgs: [], updated: Date.now() }; selFiles = []; selKbs = []; }
  function persist() {
    if (!cur || !cur.msgs.some((m) => m.content || m.error)) return;
    cur.updated = Date.now();
    if (!cur.title) { const q = cur.msgs.find((m) => m.role === 'user'); cur.title = q ? q.content.slice(0, 60) : 'Conversation'; }
    convs = [cur].concat(convs.filter((c) => c.id !== cur.id)).sort((a, b) => b.updated - a.updated).slice(0, MAX_CONVS);
    store.save(embed ? 'convs.embed' : 'convs', convs);
  }

  // ---------------------------------------------------------------- rendu Markdown (tout le texte est échappé)
  const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  function inline(s) {
    return esc(s)
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
      .replace(/(^|[\s(])\*([^*\s][^*]*)\*/g, '$1<em>$2</em>')
      .replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>')
      .replace(/\[(\d+)\](?!\()/g, '<button type="button" class="cite" data-n="$1" title="Voir la source $1">$1</button>');
  }
  const LIST = /^\s*([-*]|\d+[.)]) /;
  function render(text) {
    const out = [], lines = text.split(NL); let i = 0;
    while (i < lines.length) {
      const line = lines[i];
      if (line.startsWith('```')) {
        const code = []; i++;
        while (i < lines.length && !lines[i].startsWith('```')) code.push(lines[i++]);
        i++; out.push('<pre><code>' + esc(code.join(NL)) + '</code></pre>');
      } else if (/^#{1,6} /.test(line)) { out.push('<h3>' + inline(line.replace(/^#+ /, '')) + '</h3>'); i++; }
      else if (LIST.test(line)) {
        const ordered = /^\s*\d/.test(line), items = [];
        while (i < lines.length && LIST.test(lines[i])) items.push('<li>' + inline(lines[i++].replace(LIST, '')) + '</li>');
        out.push((ordered ? '<ol>' : '<ul>') + items.join('') + (ordered ? '</ol>' : '</ul>'));
      } else if (line.startsWith('> ')) {
        const q = []; while (i < lines.length && lines[i].startsWith('> ')) q.push(inline(lines[i++].slice(2)));
        out.push('<blockquote>' + q.join('<br>') + '</blockquote>');
      } else if (!line.trim()) i++;
      else {
        const para = [];
        while (i < lines.length && lines[i].trim() && !lines[i].startsWith('```') && !/^#{1,6} /.test(lines[i]) && !LIST.test(lines[i]) && !lines[i].startsWith('> ')) para.push(inline(lines[i++]));
        out.push('<p>' + para.join('<br>') + '</p>');
      }
    }
    return out.join('');
  }

  // ---------------------------------------------------------------- squelette
  const h = (tag, attrs, children) => {
    const n = document.createElement(tag);
    Object.keys(attrs || {}).forEach((k) => { if (k === 'text') n.textContent = attrs[k]; else if (k.startsWith('on')) n.addEventListener(k.slice(2), attrs[k]); else if (attrs[k] !== false && attrs[k] != null) n.setAttribute(k, attrs[k] === true ? '' : attrs[k]); });
    (children || []).forEach((c) => c && n.appendChild(typeof c === 'string' ? document.createTextNode(c) : c));
    return n;
  };

  function build() {
    el.side = h('aside', { class: 'side', 'aria-label': 'Conversations' });
    el.convs = h('div', { class: 'convs' });
    el.brandName = h('span', { text: 'Assistant' });
    el.side.appendChild(h('div', { class: 'side-head' }, [
      h('div', { class: 'brand' }, [h('span', { class: 'dot' }), el.brandName]),
      h('button', { class: 'btn primary', type: 'button', onclick: () => { startNew(); closeSide(); } }, ['+ Nouvelle conversation']),
    ]));
    el.side.appendChild(el.convs);
    el.side.appendChild(h('div', { class: 'side-foot' }, [h('span', { text: 'Historique sur cet appareil' }), embed ? null : h('a', { href: '/docs', text: 'API' })]));

    el.agentSel = h('select', { 'aria-label': 'Agent', onchange: () => { cur.agent = el.agentSel.value; selFiles = []; selKbs = []; loadFiles(); renderAll(); } });
    el.title = h('h1', { class: 'brand-top', text: '' });
    el.exportBtn = h('button', { class: 'btn', type: 'button', title: 'Exporter la conversation en Markdown', onclick: exportMd }, ['Exporter']);
    el.themeBtn = h('button', { class: 'btn icon', type: 'button', 'aria-label': 'Changer de thème', onclick: toggleTheme }, ['◐']);
    el.sideBtn = h('button', { class: 'btn icon', id: 'toggle-side', type: 'button', 'aria-label': 'Historique', onclick: () => el.side.classList.toggle('open') }, ['☰']);
    const top = h('div', { class: 'top' }, [el.sideBtn, el.title, h('span', { class: 'grow' }), el.agentSel, el.exportBtn, el.themeBtn]);

    el.thread = h('div', { class: 'thread' });
    el.scroll = h('div', { class: 'scroll', role: 'log', 'aria-live': 'polite' }, [el.thread]);
    el.scroll.addEventListener('click', onThreadClick);

    el.input = h('textarea', { rows: '1', placeholder: 'Votre question…', 'aria-label': 'Votre question', maxlength: '8000' });
    el.input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); submit(); } });
    el.input.addEventListener('input', () => { el.input.style.height = 'auto'; el.input.style.height = Math.min(el.input.scrollHeight, 180) + 'px'; });
    el.kbBtn = h('button', { class: 'btn', type: 'button', 'aria-haspopup': 'dialog', onclick: () => togglePop('kb') });
    el.fileBtn = h('button', { class: 'btn', type: 'button', 'aria-haspopup': 'dialog', onclick: () => togglePop('files') });
    el.sendBtn = h('button', { class: 'btn primary', type: 'button', onclick: () => (busy ? stop() : submit()) });
    el.pop = h('div', { class: 'pop', hidden: true, role: 'dialog' });
    el.notice = h('div', { class: 'notice' });
    const tools = h('div', { class: 'tools' }, [el.pop, el.kbBtn, el.fileBtn, h('span', { class: 'grow' }), el.sendBtn]);
    const composer = h('div', { class: 'composer-wrap' }, [el.notice, h('div', { class: 'composer' }, [el.input, tools])]);

    el.main = h('main', { class: 'main' }, [top, el.scroll, composer]);
    root.append(el.side, el.main);
    document.addEventListener('click', (e) => { if (!el.pop.hidden && !e.target.closest('.pop') && !e.target.closest('[aria-haspopup]')) el.pop.hidden = true; });
  }

  // ---------------------------------------------------------------- vues
  const closeSide = () => el.side.classList.remove('open');
  function renderAll() { renderConvs(); renderHeader(); renderThread(); renderTools(); }

  function renderConvs() {
    el.convs.textContent = '';
    convs.forEach((c) => {
      el.convs.appendChild(h('div', { class: 'conv' + (cur && c.id === cur.id ? ' on' : '') }, [
        h('button', { class: 'title', type: 'button', title: c.title, text: c.title || 'Conversation', onclick: () => { if (busy) return; cur = c; selFiles = []; selKbs = []; loadFiles(); renderAll(); closeSide(); } }),
        h('button', { class: 'del', type: 'button', 'aria-label': 'Supprimer', onclick: () => { if (busy && cur && c.id === cur.id) return; convs = convs.filter((x) => x.id !== c.id); store.save(embed ? 'convs.embed' : 'convs', convs); if (cur && cur.id === c.id) startNew(); else renderConvs(); }, text: '✕' }),
      ]));
    });
  }

  function renderHeader() {
    const w = info.widget || {};
    const name = (embed && w.title) || info.name || 'Assistant';
    el.brandName.textContent = name; el.title.textContent = name; document.title = name;
    el.agentSel.textContent = '';
    agents.forEach((a) => el.agentSel.appendChild(h('option', { value: a.id, text: a.name + (a.role ? ' — ' + a.role : '') })));
    el.agentSel.value = cur.agent || '';
    el.agentSel.hidden = agents.length < 2;
    el.exportBtn.disabled = !cur.msgs.length;
  }

  function renderTools() {
    const a = agentOf(cur.agent), kbs = a ? a.knowledge_bases : [];
    const active = selKbs.filter((id) => kbs.some((k) => k.id === id));
    el.kbBtn.textContent = kbs.length ? 'Bases · ' + (active.length ? active.length + '/' + kbs.length : 'toutes (' + kbs.length + ')') : 'Aucune base';
    el.kbBtn.disabled = !kbs.length;
    el.fileBtn.textContent = selFiles.length ? 'Fichiers · ' + selFiles.length : 'Fichiers';
    el.fileBtn.hidden = !files.length;
    el.sendBtn.textContent = busy ? 'Arrêter' : 'Envoyer';
    el.input.disabled = false;
  }

  function sourceBlock(citations) {
    if (!citations || !citations.length) return null;
    const d = h('details', { class: 'sources' }, [h('summary', { text: citations.length + (citations.length > 1 ? ' sources' : ' source') })]);
    citations.forEach((c) => {
      d.appendChild(h('div', { class: 'source', 'data-n': String(c.index) }, [
        h('b', { text: '[' + c.index + '] ' + c.path + (c.end_line ? ' — lignes ' + c.start_line + '–' + c.end_line : '') }),
        h('pre', { text: c.snippet }),
      ]));
    });
    return d;
  }

  function messageNode(m, i, last) {
    if (m.role === 'user') {
      const meta = h('div', { class: 'meta' }, [h('button', { type: 'button', text: '✎ Modifier', title: 'Modifier cette question et la renvoyer (la suite est retirée)', onclick: () => editQuestion(i) })]);
      return h('div', { class: 'msg user' }, [h('div', { class: 'bubble', text: m.content }), busy ? null : meta]);
    }
    const body = h('div', { class: 'bubble' });
    if (m.error && !m.content) body.textContent = "L'agent n'a pas pu répondre : " + m.error;
    else { body.innerHTML = render(m.content || ''); if (m.pending) body.classList.add('typing'); }
    const node = h('div', { class: 'msg bot' + (m.error ? ' err' : '') }, [body]);
    const src = sourceBlock(m.citations); if (src) node.appendChild(src);
    if (!m.pending) {
      const meta = h('div', { class: 'meta' });
      if (m.rewritten) meta.appendChild(h('span', { class: 'rewrite', text: 'Recherche : « ' + m.rewritten + ' »' }));
      meta.appendChild(h('button', { type: 'button', 'aria-pressed': String(m.feedback === 'up'), title: 'Réponse utile', text: '👍', onclick: () => rate(i, 'up') }));
      meta.appendChild(h('button', { type: 'button', 'aria-pressed': String(m.feedback === 'down'), title: 'Réponse à côté', text: '👎', onclick: () => rate(i, 'down') }));
      meta.appendChild(h('button', { type: 'button', 'aria-label': 'Copier la réponse', text: 'Copier', onclick: (e) => { navigator.clipboard && navigator.clipboard.writeText(m.content || '').then(() => { e.target.textContent = 'Copié'; setTimeout(() => { e.target.textContent = 'Copier'; }, 1200); }); } }));
      if (last && !busy) {
        meta.appendChild(h('button', { type: 'button', text: '↻ Régénérer', onclick: () => regenerate(false) }));
        meta.appendChild(h('button', { type: 'button', text: 'Avec plus de contexte', title: 'Relance avec davantage d’extraits', onclick: () => regenerate(true) }));
      }
      node.appendChild(meta);
    }
    return node;
  }

  function heroNode() {
    const a = agentOf(cur.agent), w = info.widget || {};
    const kbs = a ? a.knowledge_bases : [];
    const hero = h('div', { class: 'hero' }, [
      h('div', { class: 'logo', 'aria-hidden': 'true' }),
      h('h2', { text: a ? 'Posez votre question à ' + a.name : 'Posez votre question' }),
      h('p', { text: (embed && w.greeting) || info.description || (a && a.role) || '' }),
      h('p', { text: kbs.length ? 'Les réponses s’appuient sur les documents indexés ; les sources sont citées sous chaque réponse.' : "Cet agent n'a aucune base de connaissance : il répondra sans document." }),
    ]);
    if (kbs.length) hero.appendChild(h('div', { class: 'chips' }, kbs.map((k) => h('span', { class: 'chip', text: k.name + ' · ' + k.files + ' fichier' + (k.files > 1 ? 's' : '') }))));
    return hero;
  }

  function renderThread() {
    el.thread.textContent = '';
    if (!cur.msgs.length) { el.thread.appendChild(heroNode()); return; }
    cur.msgs.forEach((m, i) => el.thread.appendChild(messageNode(m, i, i === cur.msgs.length - 1)));
    scrollDown();
  }
  const scrollDown = () => { el.scroll.scrollTop = el.scroll.scrollHeight; };

  function onThreadClick(e) {
    const t = e.target;
    if (!t.classList || !t.classList.contains('cite')) return;
    const msg = t.closest('.msg'), d = msg && msg.querySelector('details.sources');
    if (!d) return;
    d.open = true;
    const box = d.querySelector('.source[data-n="' + t.dataset.n + '"]');
    if (box) { box.classList.add('flash'); box.scrollIntoView({ block: 'nearest' }); setTimeout(() => box.classList.remove('flash'), 1600); }
  }

  // ---------------------------------------------------------------- fenêtres (bases, fichiers)
  let popKind = null;
  function togglePop(kind) {
    if (!el.pop.hidden && popKind === kind) { el.pop.hidden = true; return; }
    popKind = kind; el.pop.textContent = ''; el.pop.hidden = false;
    if (kind === 'kb') fillKbPop(); else fillFilesPop();
  }
  function fillKbPop() {
    const a = agentOf(cur.agent), kbs = a ? a.knowledge_bases : [];
    el.pop.appendChild(h('h4', { text: 'Bases interrogées' }));
    kbs.forEach((k) => {
      const box = h('input', { type: 'checkbox' }); box.checked = !selKbs.length || selKbs.includes(k.id);
      box.addEventListener('change', () => {
        const all = kbs.map((x) => x.id), now = new Set(selKbs.length ? selKbs : all);
        if (box.checked) now.add(k.id); else now.delete(k.id);
        if (!now.size) { box.checked = true; return; }
        selKbs = now.size === all.length ? [] : Array.from(now); renderTools();
      });
      el.pop.appendChild(h('label', {}, [box, h('span', { text: k.name + ' (' + k.files + ' fichiers)' })]));
    });
    el.pop.appendChild(h('hr'));
    const w = h('input', { type: 'checkbox' }); w.checked = wide; w.addEventListener('change', () => { wide = w.checked; });
    const r = h('input', { type: 'checkbox' }); r.checked = rerank; r.addEventListener('change', () => { rerank = r.checked; });
    el.pop.appendChild(h('label', {}, [w, h('span', { text: 'Plus de contexte (davantage d’extraits)' })]));
    el.pop.appendChild(h('label', {}, [r, h('span', { text: 'Re-classer avec le modèle (plus précis, plus lent)' })]));
  }
  function fillFilesPop() {
    el.pop.appendChild(h('h4', { text: 'Limiter la recherche à des fichiers' }));
    const q = h('input', { type: 'search', placeholder: 'Filtrer la liste…', 'aria-label': 'Filtrer les fichiers' });
    const list = h('div', { class: 'list' });
    const draw = () => {
      list.textContent = '';
      const needle = q.value.trim().toLowerCase(), shown = files.filter((f) => f.toLowerCase().includes(needle));
      shown.slice(0, 200).forEach((f) => {
        const box = h('input', { type: 'checkbox' }); box.checked = selFiles.includes(f);
        box.addEventListener('change', () => { selFiles = box.checked ? selFiles.concat([f]) : selFiles.filter((x) => x !== f); renderTools(); renderChips(); });
        list.appendChild(h('label', {}, [box, h('span', { text: f })]));
      });
      if (shown.length > 200) list.appendChild(h('small', { text: 'Seuls les 200 premiers fichiers sont listés : affinez avec le filtre.' }));
    };
    q.addEventListener('input', draw); draw();
    el.pop.append(q, list, h('button', { class: 'btn', type: 'button', text: 'Tout effacer', onclick: () => { selFiles = []; renderTools(); renderChips(); draw(); } }));
  }
  function renderChips() {
    el.notice.textContent = '';
    selFiles.forEach((f) => el.notice.appendChild(h('span', { class: 'chip' }, [f, h('button', { type: 'button', 'aria-label': 'Retirer ' + f, text: '✕', onclick: () => { selFiles = selFiles.filter((x) => x !== f); renderTools(); renderChips(); } })])));
  }

  // ---------------------------------------------------------------- échange
  function patchLast(fn) { const m = cur.msgs[cur.msgs.length - 1]; fn(m); const node = el.thread.lastElementChild; const fresh = messageNode(m, cur.msgs.length - 1, true); const was = node && node.querySelector('details.sources'), now = fresh.querySelector('details.sources'); if (was && now) now.open = was.open; if (node) el.thread.replaceChild(fresh, node); }

  async function ask(question, before) {
    busy = true; el.input.value = ''; el.input.style.height = 'auto'; renderTools();
    const history = before.filter((m) => !m.error && m.content).map((m) => ({ role: m.role, content: m.content }));
    cur.msgs = before.concat([{ role: 'user', content: question }, { role: 'assistant', content: '', pending: true }]);
    renderThread(); renderConvs();
    abort = new AbortController();
    const body = { agent: cur.agent, question, history, files: selFiles, kbs: selKbs, wide, rerank };
    wide = false;
    try {
      const res = await api('/api/chat/stream', { method: 'POST', body: JSON.stringify(body), signal: abort.signal });
      if (!res.ok) throw new Error(await errorOf(res));
      const reader = res.body.getReader(), dec = new TextDecoder(); let buf = '';
      const handle = (block) => {
        const data = block.split(NL).filter((l) => l.startsWith('data:')).map((l) => l.slice(5).replace(/^ /, '')).join(NL);
        if (!data) return;
        let ev; try { ev = JSON.parse(data); } catch (e) { return; }
        const m = cur.msgs[cur.msgs.length - 1];
        if (ev.type === 'rewritten') m.rewritten = ev.query;
        else if (ev.type === 'sources') m.citations = ev.citations || [];
        else if (ev.type === 'delta') m.content += ev.text;
        else if (ev.type === 'error') m.error = ev.message;
        patchLast(() => {});
        if (ev.type === 'delta') scrollDown();
      };
      for (;;) {
        const r = await reader.read();
        if (r.done) { if (buf.trim()) handle(buf); break; }
        buf += dec.decode(r.value, { stream: true }).replace(/\r/g, '');
        let cut; while ((cut = buf.indexOf(NL + NL)) >= 0) { handle(buf.slice(0, cut)); buf = buf.slice(cut + 2); }
      }
    } catch (e) {
      const m = cur.msgs[cur.msgs.length - 1];
      if (e.name !== 'AbortError') m.error = e.message || String(e);
    } finally {
      const m = cur.msgs[cur.msgs.length - 1]; delete m.pending;
      if (!m.content && !m.error) cur.msgs.pop();
      busy = false; abort = null; persist(); renderAll(); el.input.focus();
    }
  }
  const stop = () => { if (abort) abort.abort(); };
  function submit() { const q = el.input.value.trim(); if (!q || busy) return; ask(q, cur.msgs.slice()); }
  function startNew() { if (busy) return; newConv(); loadFiles(); renderAll(); renderChips(); el.input.focus(); }
  function editQuestion(i) { if (busy || !cur.msgs[i] || cur.msgs[i].role !== 'user') return; const q = cur.msgs[i].content; cur.msgs = cur.msgs.slice(0, i); persist(); renderAll(); el.input.value = q; el.input.focus(); }
  function regenerate(more) {
    const n = cur.msgs.length; if (busy || n < 2) return;
    const q = cur.msgs[n - 2]; if (q.role !== 'user') return;
    wide = more || wide; ask(q.content, cur.msgs.slice(0, n - 2));
  }
  function rate(i, v) { const m = cur.msgs[i]; if (!m) return; if (m.feedback === v) delete m.feedback; else m.feedback = v; persist(); renderThread(); }

  function exportMd() {
    const a = agentOf(cur.agent), out = ['# ' + (cur.title || 'Conversation'), '', 'Agent : ' + (a ? a.name : '')];
    cur.msgs.forEach((m) => {
      if (m.role === 'user') { out.push('', '**Question**', '', m.content); return; }
      out.push('', '**Réponse**' + (m.feedback === 'up' ? ' 👍' : m.feedback === 'down' ? ' 👎' : ''), '', m.content || (m.error ? '_Erreur : ' + m.error + '_' : ''));
      if (m.citations && m.citations.length) { out.push('', 'Sources :'); m.citations.forEach((c) => out.push('- [' + c.index + '] ' + c.path + ' (lignes ' + c.start_line + '-' + c.end_line + ')')); }
    });
    const url = URL.createObjectURL(new Blob([out.join(NL) + NL], { type: 'text/markdown' }));
    const link = h('a', { href: url, download: ((cur.title || 'conversation').replace(/[^\p{L}\p{N}]+/gu, '-').replace(/^-|-$/g, '').slice(0, 50) || 'conversation') + '.md' });
    document.body.appendChild(link); link.click(); link.remove(); setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') { el.pop.hidden = true; closeSide(); } });

  // ---------------------------------------------------------------- thème et démarrage
  function applyTheme(t) { if (t) document.documentElement.dataset.theme = t; else delete document.documentElement.dataset.theme; }
  function toggleTheme() {
    const dark = document.documentElement.dataset.theme ? document.documentElement.dataset.theme === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches;
    const next = dark ? 'light' : 'dark'; store.save('theme', next); applyTheme(next);
  }
  applyTheme(store.load('theme', null) || (matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : null));

  async function loadFiles() {
    files = [];
    if (!cur || !cur.agent) { renderTools(); return; }
    const id = cur.agent;
    try { const r = await api('/api/agents/' + encodeURIComponent(id) + '/files'); const list = r.ok ? await r.json() : []; if (cur && cur.agent === id) files = Array.isArray(list) ? list : []; } catch (e) { files = []; }
    renderTools();
  }

  async function start() {
    build();
    try {
      const [i, a] = await Promise.all([api('/api/info').then((r) => (r.ok ? r.json() : errorOf(r).then((m) => { throw new Error(m); }))), api('/api/agents').then((r) => r.json())]);
      info = i; agents = Array.isArray(a) ? a : [];
    } catch (e) {
      newConv(); renderAll();
      el.thread.textContent = ''; el.thread.appendChild(h('div', { class: 'hero' }, [h('h2', { text: 'Service indisponible' }), h('p', { text: String(e.message || e) })]));
      return;
    }
    const accent = info.widget && info.widget.accent;
    if (accent) document.documentElement.style.setProperty('--accent', accent);
    newConv();
    renderAll(); loadFiles(); el.input.focus();
  }
  start();
})();
