/** Fournisseurs LLM proposés partout dans l'interface (un seul endroit à tenir à jour). */
export const PROVIDERS = [
  { value: 'gemini' as const, label: 'Google Gemini' },
  { value: 'claude_code' as const, label: 'Claude Code (abonnement Max/Pro)' },
  { value: 'anthropic' as const, label: 'Anthropic' },
  { value: 'openai' as const, label: 'OpenAI' },
  { value: 'ollama' as const, label: 'Ollama (local)' },
]
