# L'automation

L'automation fait bouger un contrôle tout seul pendant la lecture : un filtre qui s'ouvre, un fondu, un refrain plus large.

## Clips d'automation

1. Faites un clic droit sur un bouton, un fader ou un commutateur et choisissez **Create automation clip**. Un clip aussi long que le morceau, ou que la plage sélectionnée, apparaît dans l'arrangeur.
2. Faites un clic droit dans le clip pour ajouter un point. Glissez les points pour les déplacer, et le petit cercle entre deux points pour courber la ligne.
3. Faites un clic droit sur un point pour choisir la forme qui le suit, saisir une valeur ou le supprimer.

Un clip se déplace, se coupe et se copie comme n'importe quel autre. Sa fenêtre a aussi un LFO qui ajoute un mouvement régulier, et une liste des contrôles qu'il déplace : un clip peut en déplacer plusieurs. Si vous bougez une commande à la main pendant la lecture, son clip n'y touche plus jusqu'au début du clip suivant de cette commande. Avec **Automation clips reset remote controls** désactivé dans le menu de l'arrangeur, il n'y touche plus jusqu'à ce que vous arrêtiez puis relanciez la lecture.

## Événements dans un pattern

**Edit automation**, dans le menu d'un contrôle, ouvre l'éditeur d'événements. Vous y dessinez des valeurs qui appartiennent au pattern et se répètent avec lui. Glissez pour dessiner, glissez avec le bouton droit pour une ligne droite. **Turn into automation clip**, dans son menu, en fait un clip.

## Contrôleurs

**MIDI learn...**, dans le même menu, suit un bouton de votre clavier. Les contrôleurs internes font la même chose sans les mains : *Lemon Peak Controller* suit le niveau d'un son, *Lemon Formula Controller* une formule. Une manette de jeu peut aussi jouer des notes et bouger des commandes : activez **Enable gamepads** dans les réglages MIDI et choisissez un script pour elle.

## Valeurs de départ

Un contrôle reste là où l'automation l'a laissé. Pour toujours partir du même endroit, faites un clic droit dessus et choisissez **Set as song start value**.

## Raccourcis de l'éditeur d'événements

{{keys:Event editor}}
