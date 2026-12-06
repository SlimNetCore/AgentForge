# 5. Plusieurs skills : des compétences réutilisables

**Objectif** : écrire des *skills*, les attacher à plusieurs agents, et combiner plusieurs skills sur un même agent. **Durée** : 15 minutes. **Niveau** : intermédiaire.

Un **skill** est une fiche de savoir-faire (« comment rédiger un compte rendu », « la check-list de revue de sécurité »). Au lieu de recopier les mêmes consignes dans le prompt de dix agents, vous les écrivez **une fois** et vous les attachez où vous voulez. Modifier le skill met à jour tous les agents qui l'utilisent.

> **Prompt ou skill ?** Le *prompt* dit **qui est** l'agent. Un *skill* dit **comment faire** une chose précise, et peut changer d'agent à agent.

## Étape 1 : écrire un premier skill

1. Dans le Studio, ouvrez l'onglet **Skills**, puis **Nouveau**.
2. Remplissez :
   - **Nom** : `style_maison`
   - **Description** : *« À appliquer à tout texte destiné à nos clients. »* La description sert à l'agent à savoir **quand** utiliser le skill : soyez précis.
   - **Instructions** :
     ```markdown
     # Style maison
     ## Étapes
     1. Écrire des phrases de 20 mots maximum.
     2. Vouvoyer le lecteur.
     3. Ne jamais employer de jargon sans l'expliquer.
     ## Format de la réponse
     Un titre, puis des paragraphes courts.
     ```
3. **Enregistrer**.

<div class="af-fig">

![L'éditeur de skill](../images/skill-editeur.png)

*À gauche, la liste des skills ; au centre, l'éditeur (avec des sections prêtes à insérer) ; à droite, les vérifications, les agents qui l'utilisent et l'aperçu de ce que lit l'agent.*
</div>

L'éditeur vous aide : il signale une description floue, un titre manquant ou un outil inconnu, et le panneau **Agents qui l'utilisent** montre qui en dépend.

## Étape 2 : attacher plusieurs skills à un agent

Dans la fiche de l'agent, section **Compétences (skills)**, choisissez un ou plusieurs skills. L'agent les reçoit **tous**, et n'applique chacun que quand la situation s'y prête.

Exemple : l'agent **Rédacteur client** porte trois skills.

| Skill | Rôle |
|---|---|
| `style_maison` | Ton et longueur des phrases |
| `mentions_legales` | Phrase obligatoire en pied de message |
| `checklist_relecture` | Vérifier orthographe et chiffres avant de répondre |

L'agent mélange ces trois savoir-faire sans que son prompt grossisse.

## Étape 3 : un même skill pour plusieurs agents

Attachez `style_maison` aussi à l'agent **Community manager** : les deux écrivent désormais avec le même style. Dans la liste des skills, la case à cocher à gauche permet de sélectionner plusieurs skills pour les exporter ou les supprimer en une fois.

## Skills « appris »

Après des exécutions réussies, la plateforme peut **proposer** un skill de sa propre initiative (par exemple une méthode qui a bien marché pour corriger une erreur récurrente). Il reste **en attente** : vous l'approuvez ou le rejetez depuis le **Dashboard**, les **Validations** ou l'onglet *Skills* (filtre *Appris*).

<div class="af-fig">

![Skills appris à valider](../images/dashboard.png)

*Sur le Dashboard : un skill appris attend votre feu vert.*
</div>

## Limiter les outils d'un skill

Un skill peut aussi **restreindre les outils** de l'agent pendant qu'il l'applique : « Outils autorisés » dans l'éditeur. C'est utile pour une revue de code qui ne doit pouvoir *que lire*. Sans restriction, l'agent garde tous ses outils.

## Mise en pratique : le Rédacteur à trois skills

1. Créez les trois skills du tableau ci-dessus (quelques lignes suffisent chacun).
2. Créez l'agent **Rédacteur client** et attachez les trois skills.
3. Lancez-le avec : *« Écris un message pour annoncer une panne de 2 heures demain à 9 h. »*
4. Ouvrez **Aperçu et essai** sur son prompt : la section *Skills* du *Prompt final* montre le poids de chacun.

<div class="af-box exo">

#### Exercice

<label><input type="checkbox" data-af="t5-a"> Créez un skill et attachez-le à <strong>deux</strong> agents différents.</label>
<label><input type="checkbox" data-af="t5-b"> Attachez <strong>trois</strong> skills à un même agent et vérifiez leur effet sur la réponse.</label>
<label><input type="checkbox" data-af="t5-c"> Modifiez un skill (changez la longueur maximale des phrases) : les deux agents suivent-ils ?</label>
<label><input type="checkbox" data-af="t5-d"> Exportez un skill (bouton <strong>Exporter</strong>) pour le partager avec un collègue.</label>

<details><summary>Combien de skills peut-on attacher ?</summary>

Autant que nécessaire, mais chacun consomme des jetons dans le contexte. Gardez des skills **courts et ciblés** (une compétence = un skill) plutôt qu'un skill fourre-tout.
</details>
</div>

<div class="af-done" data-tuto="t5"></div>

Suite : [6. Rédaction avec relecture en boucle](06-revue.md). Plus de détails : [Skills, connaissance et connecteurs](../skills-knowledge.md).
