# Enregistrement des voix

Conception retenue le 30 novembre 2026. Tout reste sur l'ordinateur, sauf une prise analysée par DDD avec l'accord de son comédien (voir Confidentialité dans le README).

## Prises

Une prise est un son mono 24 bits à la cadence du micro, placé par son instant dans le film (en secondes depuis la première image)
et par son rôle. Le DetX n'identifie pas ses phrases : corriger un texte, ou changer le timestamp, ne perd aucune prise.
Le micro tourne pendant l'élan (2 s par défaut) : une attaque en avance n'est pas coupée.
Le calage tient compte du retard de la sortie et du micro ; chaque prise se décale ensuite à la milliseconde.
Une seule prise est retenue par rôle et par instant.

Une phrase déplacée entière emmène ses prises, et Annuler les ramène. Une prise de boucle ne bouge que si toutes ses phrases bougent
ensemble. Ces déplacements ne s'écrivent qu'avec le document : s'il est fermé sans être enregistré, les prises restent à leur place.

## Voix libre

Une voix libre ne dépend d'aucune phrase : elle part de la tête de lecture et dure jusqu'à l'arrêt. Elle peut porter un rôle, ou aucun.
Elle reste à sa place dans le film quand des phrases bougent, quand la rythmo est décalée ou quand on suit un nouveau montage.
Toutes les voix libres sont listées ensemble, et chacune se retient à part. Elles s'entendent à la lecture et s'exportent avec les autres,
sur une piste à elles. Elles ne comptent pas dans l'avancement, et DDD ne les analyse pas : il n'y a pas de texte à comparer.
Un Rythmeo plus ancien lit le reste du fichier `.prises`, mais ne sait pas présenter ces voix.

## Bases

Deux bases SQLite au même format :

- la base de travail, `Prises/<film>.prises` dans les données de Rythmeo, où l'on enregistre ;
- `film.prises`, à côté du `.detx`, mise à jour entre deux prises et à la fermeture.

Chacune sert de copie de secours à l'autre. Elles se fusionnent prise par prise : le son ne change jamais une fois terminé,
et la description la plus récente l'emporte. Un disque réseau ou un dossier synchronisé n'est donc jamais écrit pendant une prise.

- Le son est écrit chaque demi-seconde, avec une empreinte CRC-32 ; un morceau illisible est repris dans l'autre base.
- Les bases sont contrôlées à l'ouverture. Une base abîmée est mise de côté (jamais effacée), et refaite d'après l'autre
  et d'après ce qui s'y lit encore.
- Une prise interrompue est retrouvée au lancement suivant.
- Supprimer met à la corbeille ; la vider efface le son et garde la trace de la suppression.
- Si la base refuse l'écriture, la prise devient un WAV dans `Secours`, réintégré à l'ouverture suivante.
- Copier un projet et sa base donne un film distinct dès qu'on ouvre la copie. « Enregistrer sous » aussi.

## Écarté de cette version

Reprise de la fin d'une prise, découpage d'une prise à plusieurs, voix de synthèse, étirement, calage automatique, chiffrement.
Les traitements lourds (séparation des voix, transcription) ne seront pas faits par Rythmeo.

## Approches écartées

Dossier de WAV (dernier recours seulement) ; projet complet dans une base (tout l'enregistrement du document changerait) ;
une base pour tout l'ordinateur (un projet ne se déplacerait plus, et désinstaller la version du Store pourrait l'effacer).
