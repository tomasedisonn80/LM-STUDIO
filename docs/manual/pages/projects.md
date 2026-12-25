# Saving and opening projects

## Saving

{key:Save} saves, {key:Save as...} saves under another name, and {key:Save new version} keeps the old file and saves a numbered new one.

The first save asks for a name and a folder:

- **Create new project folder** gives the song a folder of its own. Leave it ticked.
- **Copy used samples to the project folder** also puts copies of the samples there, so the folder holds all it needs.
- **Move** takes recordings and rendered audio you made before the first save into the folder.

Projects are `.lemon` files.

## Moving a song to another computer

**FILE > Export zipped project...** packs the project with its samples and recordings into one file, and lists anything it could not find. Plugins from other makers are not packed: install them on the other computer too.

## Opening FL Studio projects

**FILE > Open...** also opens `.flp` files from FL Studio 10 and later. The original file is never changed: saving makes a new `.lemon` file. Many of FL Studio's own plugins are replaced by Lemon Studio's. For some, FL Studio's settings cannot be read, so the sound will differ. Each plugin's page says so.

## Backups

Lemon Studio backs up a changed project while you work. After a crash, the next start offers the last backup. **FILE > Restore backup...** goes back by hand. How often, and how many are kept, is in **OPTIONS > File settings**.

## Missing sounds

If a sample was moved or deleted, a list of missing files opens with the project. Choose a folder to search, or point to the file.
