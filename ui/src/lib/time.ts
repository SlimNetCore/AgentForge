const pad = (n: number, len = 2) => String(n).padStart(len, '0')

/** Heure précise à la milliseconde : 22:47:23.412 */
export const fmtClockMs = (iso: string | number | Date): string => {
  const d = new Date(iso)
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`
}

/** Date et heure précises à la milliseconde : 05/12/2026 22:47:23.412 */
export const fmtStamp = (iso: string | number | Date): string => {
  const d = new Date(iso)
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()} ${fmtClockMs(d)}`
}
