# Projekte speichern und öffnen

## Speichern

{key:Save} speichert, {key:Save as...} speichert unter einem anderen Namen, und {key:Save new version} behält die alte Datei und speichert eine neue mit Nummer.

Beim ersten Speichern wirst du nach einem Namen und einem Ordner gefragt:

- **Create new project folder** gibt dem Song einen eigenen Ordner. Lass es angehakt.
- **Copy used samples to the project folder** legt auch Kopien der Samples dort ab, damit der Ordner alles Nötige enthält.
- **Move** bringt Aufnahmen und gerendertes Audio aus der Zeit vor dem ersten Speichern in den Ordner.

Projekte sind `.lemon`-Dateien.

## Einen Song auf einen anderen Computer bringen

**FILE > Export zipped project...** packt das Projekt mit seinen Samples und Aufnahmen in eine Datei und führt auf, was nicht zu finden war. Plugins anderer Hersteller werden nicht eingepackt: Installiere sie auch auf dem anderen Computer.

## FL-Studio-Projekte öffnen

**FILE > Open...** öffnet auch `.flp`-Dateien ab FL Studio 10. Die ursprüngliche Datei wird nie verändert: Beim Speichern entsteht eine neue `.lemon`-Datei. Viele der FL-Studio-eigenen Plugins werden durch die von Lemon Studio ersetzt. Bei manchen lassen sich die Einstellungen aus FL Studio nicht lesen, dann klingt es anders. Das steht auf der Seite des jeweiligen Plugins.

## Sicherungen

Lemon Studio sichert ein geändertes Projekt, während du arbeitest. Nach einem Absturz bietet der nächste Start die letzte Sicherung an. **FILE > Restore backup...** geht von Hand zurück. Wie oft gesichert wird und wie viele bleiben, steht unter **OPTIONS > File settings**.

## Fehlende Sounds

Wurde ein Sample verschoben oder gelöscht, öffnet sich mit dem Projekt eine Liste der fehlenden Dateien. Wähle einen Ordner zum Durchsuchen oder zeige auf die Datei.
