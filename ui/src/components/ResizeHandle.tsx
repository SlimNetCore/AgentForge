import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'

interface HandleProps {
  width: number
  min: number
  max: number
  onResize: (width: number) => void
  onReset: () => void
}

/** Largeur d'un panneau, réglable à la souris ou au clavier et gardée sur cette machine. */
export function useResizableWidth(key: string, initial: number, min: number, max: number) {
  // Le panneau ne dépasse jamais 70 % de la fenêtre : le reste de l'écran doit rester utilisable.
  const clamp = useCallback((w: number) => Math.round(Math.max(Math.min(min, window.innerWidth * 0.7), Math.min(max, window.innerWidth * 0.7, w))), [min, max])
  const [width, setWidth] = useState(() => {
    const saved = Number(localStorage.getItem(key))
    return clamp(saved > 0 ? saved : Math.min(initial, window.innerWidth * 0.45))
  })

  useEffect(() => {
    const fit = () => setWidth((w) => clamp(w))
    window.addEventListener('resize', fit)
    return () => window.removeEventListener('resize', fit)
  }, [clamp])

  const onResize = useCallback(
    (w: number) => {
      const next = clamp(w)
      localStorage.setItem(key, String(next))
      setWidth(next)
    },
    [clamp, key],
  )
  const onReset = useCallback(() => {
    localStorage.removeItem(key)
    setWidth(clamp(initial))
  }, [clamp, initial, key])

  return { width, handle: { width, min, max, onResize, onReset } satisfies HandleProps }
}

/** Trait de séparation à faire glisser, placé à droite du panneau qu'il redimensionne. */
export function ResizeHandle({ width, min, max, onResize, onReset, label }: HandleProps & { label: string }) {
  const start = useRef<{ x: number; width: number } | null>(null)

  const down = (e: PointerEvent<HTMLDivElement>) => {
    start.current = { x: e.clientX, width }
    e.currentTarget.setPointerCapture(e.pointerId)
  }
  const move = (e: PointerEvent<HTMLDivElement>) => {
    if (start.current) onResize(start.current.width + e.clientX - start.current.x)
  }
  const up = () => {
    start.current = null
  }
  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    const step = e.shiftKey ? 48 : 16
    if (e.key === 'ArrowLeft') onResize(width - step)
    else if (e.key === 'ArrowRight') onResize(width + step)
    else if (e.key === 'Home') onResize(min)
    else if (e.key === 'End') onResize(max)
    else return
    e.preventDefault()
  }

  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={width}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      title="Faites glisser pour redimensionner (double-clic : largeur d’origine)"
      data-testid="resize-handle"
      onPointerDown={down}
      onPointerMove={move}
      onPointerUp={up}
      onPointerCancel={up}
      onDoubleClick={onReset}
      onKeyDown={key}
      className="group relative w-1.5 cursor-col-resize touch-none border-l outline-none select-none hover:bg-primary/30 focus-visible:bg-primary/40 active:bg-primary/40"
    >
      <span aria-hidden className="absolute top-1/2 left-1/2 h-8 w-0.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-border group-hover:bg-primary" />
    </div>
  )
}
