/** Sépare le texte d'une réponse de ses lignes « Suggestion : … », proposées ensuite comme boutons. */
export function splitSuggestions(content: string): { text: string; suggestions: string[] } {
  const suggestions: string[] = []
  const kept: string[] = []
  for (const line of content.split('\n')) {
    const m = /^\s*(?:[-*•]\s*)?\**Suggestion\s*:\**\s*(.+?)\s*$/i.exec(line)
    if (m) suggestions.push(m[1].replace(/\*+/g, '').trim())
    else kept.push(line)
  }
  return { text: kept.join('\n').trimEnd(), suggestions: suggestions.slice(0, 4) }
}
