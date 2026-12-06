/* Widget AgentForge : <script src="https://…/widget.js" data-key="…"></script>
   Ajoute une bulle flottante ; le chat s'ouvre dans une iframe isolée (aucun conflit de styles avec la page hôte). */
(function () {
  'use strict';
  var cfg = /*CONFIG*/{};
  var script = document.currentScript;
  if (!script || document.getElementById('agentforge-widget')) return;
  var base = new URL(script.src).origin;
  var key = script.getAttribute('data-key') || '';
  var accent = script.getAttribute('data-accent') || cfg.accent || '#2f5fd0';
  var left = (script.getAttribute('data-position') || cfg.position) === 'left';
  var title = script.getAttribute('data-title') || cfg.title || 'Assistant';

  var host = document.createElement('div');
  host.id = 'agentforge-widget';
  var shadow = host.attachShadow ? host.attachShadow({ mode: 'open' }) : host;
  var side = left ? 'left:20px' : 'right:20px';
  shadow.innerHTML =
    '<style>' +
    '.b{position:fixed;bottom:20px;' + side + ';width:58px;height:58px;border-radius:50%;border:0;background:' + accent + ';color:#fff;cursor:pointer;box-shadow:0 6px 20px rgba(0,0,0,.28);z-index:2147483646;display:flex;align-items:center;justify-content:center;transition:transform .15s}' +
    '.b:hover{transform:scale(1.06)}.b:focus-visible{outline:3px solid #fff;outline-offset:2px;box-shadow:0 0 0 5px ' + accent + '}' +
    '.f{position:fixed;bottom:90px;' + side + ';width:min(400px,calc(100vw - 24px));height:min(640px,calc(100vh - 110px));border:0;border-radius:16px;background:#fff;box-shadow:0 12px 40px rgba(0,0,0,.3);z-index:2147483647;display:none}' +
    '.f.o{display:block}@media(max-width:480px){.f{inset:0;width:100vw;height:100vh;border-radius:0;bottom:0;left:0;right:0}}' +
    '@media(prefers-reduced-motion:reduce){.b{transition:none}}' +
    '</style>';
  var btn = document.createElement('button');
  btn.className = 'b'; btn.type = 'button'; btn.setAttribute('aria-label', 'Ouvrir ' + title); btn.setAttribute('aria-expanded', 'false');
  btn.innerHTML = '<svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1-4.6A8 8 0 1 1 21 12z"/></svg>';
  var frame = null;
  btn.addEventListener('click', function () {
    if (!frame) {
      frame = document.createElement('iframe');
      frame.className = 'f'; frame.title = title;
      frame.allow = 'clipboard-write';
      // La clé passe dans le fragment : elle n'est jamais envoyée dans une requête de page.
      frame.src = base + '/embed' + (key ? '#k=' + encodeURIComponent(key) : '');
      shadow.appendChild(frame);
    }
    var open = !frame.classList.contains('o');
    frame.classList.toggle('o', open);
    btn.setAttribute('aria-expanded', String(open));
  });
  document.addEventListener('keydown', function (e) { if (e.key === 'Escape' && frame && frame.classList.contains('o')) { frame.classList.remove('o'); btn.setAttribute('aria-expanded', 'false'); btn.focus(); } });
  shadow.appendChild(btn);
  document.body.appendChild(host);
})();
