# Enregistrer et ouvrir des projets

## Enregistrer

{key:Save} enregistre, {key:Save as...} enregistre sous un autre nom, et {key:Save new version} garde l'ancien fichier et en enregistre un nouveau, numéroté.

La première fois, un nom et un dossier sont demandés :

- **Create new project folder** donne au morceau son propre dossier. Laissez cette case cochée.
- **Copy used samples to the project folder** y place aussi des copies des échantillons, pour que le dossier contienne tout le nécessaire.
- **Move** déplace dans le dossier les enregistrements et l'audio rendu que vous avez faits avant la première sauvegarde.

Les projets sont des fichiers `.lemon`.

## Passer un morceau sur un autre ordinateur

**FILE > Export zipped project...** réunit le projet, ses échantillons et ses enregistrements dans un seul fichier, et liste ce qui n'a pas été trouvé. Les plugins d'autres fabricants ne sont pas inclus : installez-les aussi sur l'autre ordinateur.

## Ouvrir des projets FL Studio

**FILE > Open...** ouvre aussi les fichiers `.flp` de FL Studio 10 et des versions suivantes. Le fichier d'origine n'est jamais modifié : l'enregistrement crée un nouveau fichier `.lemon`. Beaucoup de plugins propres à FL Studio sont remplacés par ceux de Lemon Studio. Pour certains, les réglages de FL Studio ne peuvent pas être lus, et le son sera donc différent. La page de chaque plugin le précise.

## Sauvegardes

Lemon Studio sauvegarde un projet modifié pendant que vous travaillez. Après un plantage, le démarrage suivant propose la dernière sauvegarde. **FILE > Restore backup...** permet de revenir en arrière à la main. Leur fréquence et leur nombre se règlent dans **OPTIONS > File settings**.

## Sons manquants

Si un échantillon a été déplacé ou supprimé, une liste des fichiers manquants s'ouvre avec le projet. Choisissez un dossier où chercher, ou indiquez le fichier.
