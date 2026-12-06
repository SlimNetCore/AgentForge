(() => {
  const root = document.documentElement
  const saved = localStorage.getItem('af-theme')
  if (saved) root.dataset.theme = saved
  const isDark = () => root.dataset.theme ? root.dataset.theme === 'dark' : matchMedia('(prefers-color-scheme: dark)').matches
  const tb = document.getElementById('theme-btn')
  const sync = () => tb && tb.setAttribute('aria-label', isDark() ? 'Passer au thème clair' : 'Passer au thème sombre')
  sync()
  tb && tb.addEventListener('click', () => {
    const next = isDark() ? 'light' : 'dark'
    root.dataset.theme = next
    localStorage.setItem('af-theme', next)
    sync()
  })
  const mb = document.getElementById('menu-btn'), nav = document.getElementById('nav')
  mb && mb.addEventListener('click', () => {
    const open = nav.classList.toggle('open')
    mb.setAttribute('aria-expanded', open)
  })
  const els = document.querySelectorAll('.reveal')
  if ('IntersectionObserver' in window) {
    const io = new IntersectionObserver(es => es.forEach(e => { if (e.isIntersecting) { e.target.classList.add('in'); io.unobserve(e.target) } }), { threshold: .12 })
    els.forEach(e => io.observe(e))
  } else els.forEach(e => e.classList.add('in'))
})()
