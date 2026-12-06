// Éléments interactifs : agrandissement des captures, avancement des tutoriels, assistant « quel lien ? ».
(function () {
  var KEY = 'agentforge-docs-v1';
  function load() { try { return JSON.parse(localStorage.getItem(KEY)) || {}; } catch (e) { return {}; } }
  function save(s) { try { localStorage.setItem(KEY, JSON.stringify(s)); } catch (e) {} }

  function lightbox() {
    document.querySelectorAll('.content main img').forEach(function (img) {
      img.addEventListener('click', function () {
        var o = document.createElement('div'); o.className = 'af-lightbox';
        var i = document.createElement('img'); i.src = img.src; i.alt = img.alt;
        o.appendChild(i); o.addEventListener('click', function () { o.remove(); });
        document.addEventListener('keydown', function esc(e) { if (e.key === 'Escape') { o.remove(); document.removeEventListener('keydown', esc); } });
        document.body.appendChild(o);
      });
    });
  }

  // Cases à cocher d'exercice : <input type="checkbox" data-af="t3-a">
  function checks() {
    var s = load();
    document.querySelectorAll('input[data-af]').forEach(function (c) {
      var k = c.getAttribute('data-af');
      c.checked = !!s[k]; c.parentElement.classList.toggle('fait', c.checked);
      c.addEventListener('change', function () {
        var st = load(); st[k] = c.checked; save(st);
        c.parentElement.classList.toggle('fait', c.checked);
      });
    });
  }

  // Bouton « j'ai terminé » : <div class="af-done" data-tuto="t3"></div>
  function done() {
    var s = load();
    document.querySelectorAll('.af-done').forEach(function (d) {
      var k = 'done-' + d.getAttribute('data-tuto');
      var b = document.createElement('button'); var t = document.createElement('span');
      function draw() { b.className = s[k] ? 'ok' : ''; b.textContent = s[k] ? '✓ Tutoriel terminé' : 'Marquer ce tutoriel comme terminé'; t.textContent = s[k] ? 'Bravo, passez au suivant.' : 'Votre avancement est gardé dans ce navigateur.'; }
      b.addEventListener('click', function () { s = load(); s[k] = !s[k]; save(s); draw(); });
      draw(); d.appendChild(b); d.appendChild(t);
    });
  }

  // Page « parcours » : <div class="af-progress-box" data-total="10"></div> + liens .af-parcours a[data-tuto]
  function parcours() {
    var s = load(); var links = document.querySelectorAll('.af-parcours a[data-tuto]'); if (!links.length) return;
    var n = 0;
    links.forEach(function (a) { if (s['done-' + a.getAttribute('data-tuto')]) { a.classList.add('fini'); n++; } });
    var bar = document.querySelector('.af-progress span'); if (bar) bar.style.width = Math.round(100 * n / links.length) + '%';
    var txt = document.querySelector('.af-progress-text'); if (txt) txt.textContent = n + ' tutoriel(s) terminé(s) sur ' + links.length;
  }

  // Assistant « quel type de lien ? » : <div class="af-chooser" data-kind="relation"></div>
  var TREE = {
    q: 'Que voulez-vous obtenir entre les deux agents ?',
    o: [
      { t: 'B travaille après A, une seule fois', r: ['Délégation', 'Le lien par défaut : B reçoit le résultat de A et continue.'] },
      { t: 'Plusieurs agents travaillent en même temps', r: ['Parallèle', 'A confie la même entrée à B, C, D… qui travaillent simultanément ; leurs résultats sont réunis.'] },
      { t: 'Traiter chaque élément d’une liste', r: ['Map', 'A produit une liste, B s’exécute une fois par élément, puis les résultats sont réunis.'] },
      { t: 'Un humain doit valider avant la suite', r: ['Approbation', 'Une demande apparaît dans les Validations ; B ne démarre qu’après votre accord.'] },
      { t: 'Reprendre un travail tant que ce n’est pas bon', q: 'Comment sait-on que c’est bon ?', o: [
        { t: 'C’est une question de qualité (style, justesse…)', r: ['Revue', 'B relit A ; tant que B ne répond pas APPROVED, A corrige. Dépasser la limite de tours fait échouer l’étape.'] },
        { t: 'C’est un fait vérifiable (tests, JSON valide…)', r: ['Boucle jusqu’à condition', 'B vérifie ; A recommence tant que la réponse de B ne contient pas le mot d’arrêt (ex. TESTS OK).'] } ] },
      { t: 'Deux agents doivent discuter, négocier ou co-écrire', r: ['Dialogue', 'A et B s’écrivent à tour de rôle jusqu’au mot d’arrêt ou à la limite de tours ; le résultat est toute la conversation.'] },
      { t: 'Suivre une branche seulement dans certains cas', r: ['Délégation avec condition', 'Ajoutez sur le lien une condition contains:MOT ou not_contains:MOT : la branche n’est suivie que si la sortie de A la satisfait.'] }
    ]
  };
  function chooser() {
    document.querySelectorAll('.af-chooser[data-kind="relation"]').forEach(function (box) {
      function ask(node) {
        box.innerHTML = '';
        var q = document.createElement('div'); q.className = 'q'; q.textContent = node.q; box.appendChild(q);
        var o = document.createElement('div'); o.className = 'opts'; box.appendChild(o);
        node.o.forEach(function (opt) {
          var b = document.createElement('button'); b.textContent = opt.t;
          b.addEventListener('click', function () { opt.r ? result(opt) : ask(opt); });
          o.appendChild(b);
        });
      }
      function result(opt) {
        box.innerHTML = '<div class="res">Utilisez un lien de type <b></b>.<br><span></span></div><p><button>Recommencer</button></p>';
        box.querySelector('b').textContent = opt.r[0]; box.querySelector('span').textContent = opt.r[1];
        box.querySelector('button').addEventListener('click', function () { ask(TREE); });
      }
      ask(TREE);
    });
  }

  function init() { lightbox(); checks(); done(); parcours(); chooser(); }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', init); else init();
})();
