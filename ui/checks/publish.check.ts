// Vérification de la publication vers un espace d'équipe :
//   node --experimental-strip-types ui/checks/publish.check.ts
import assert from 'node:assert/strict'

import { publishSummary, spaceAddress } from '../src/components/team/publish.ts'

assert.equal(spaceAddress(' equipe.fr/ '), 'https://equipe.fr')
assert.equal(spaceAddress('http://localhost:8787//'), 'http://localhost:8787')
assert.equal(spaceAddress('https://equipe.fr'), 'https://equipe.fr')

const none = { agents_created: [], skills_created: [], pipelines_created: [], warnings: [] }
assert.deepEqual(publishSummary({ ...none, agents_created: ['A', 'B', 'C'], pipelines_created: ['Support'] }), ['« Support » est publié : 3 agents créés.', 'Les clés API ne sont pas transférées : saisissez-les dans les Paramètres de l’espace.'])
assert.equal(publishSummary({ ...none, agents_created: ['A'], skills_created: ['S', 'T'], pipelines_created: ['P (2)'] })[0], '« P (2) » est publié : 1 agent créé, 2 compétences créées.')
assert.equal(publishSummary(none)[0], 'Le pipeline est publié.', 'rien de créé en plus du pipeline')
assert.equal(publishSummary({ ...none, warnings: ['Les serveurs MCP… n’ont pas été importés'] }).length, 3, 'les avertissements suivent')
console.log('publish.check ok')
