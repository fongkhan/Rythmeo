Rythmeo 0.11.0

- Nouveau logo ; les fichiers .detx ont leur propre icône.
- La barre du bas passe de VO à VI d'un clic ; sans fichier VI, le bouton VI est grisé.
- Le volume se règle aussi dans la barre du bas.
- Les signes de fin portent une barre d'arrêt : on les distingue des débuts sans les couleurs.
- Préférences : taille de l'interface (100 à 200 %), contraste renforcé, et rouvrir le dernier projet au lancement.

Rythmeo 0.10.0

- Édition > Proposer des phrases depuis le son : les passages où l'on parle deviennent des phrases vides, à cocher avant de les ajouter. Seul le volume compte : une musique forte peut gêner ; la voix séparée par DDD donne le meilleur résultat.
- Les prises suivent leur phrase quand on la déplace ou qu'on décale la rythmo, et reviennent avec Annuler. Une prise de boucle ne bouge que si toutes ses phrases bougent ensemble.
- Une phrase sans fin se déplace jusqu'à sa voisine ; une phrase déjà calée sur un changement de plan y reste.
- Une phrase et ses signes se glissent à la souris même pendant la saisie de son texte, qui est alors validée.
- Une phrase sans fin montre un signe de fin estompé au bout de son texte : le tirer pose la fin et étire le texte.
- K lit en boucle même avec Verr. Maj.
- Le filtre du script revient à « Toutes les phrases » à l'ouverture d'un autre projet.
- La fenêtre F1 montre les raccourcis modifiés aussi sur les lignes à deux touches.

Rythmeo 0.9.0

- Séance d'enregistrement (pied du panneau Voix, « Avancement ») : pour chaque rôle, les phrases déjà enregistrées sur le total, et par boucle ce qui reste à faire.
- Ctrl + Maj + N va à la phrase suivante du rôle qui n'a pas encore de voix gardée.
- Plan de séance (menu Voix) : une page web qui liste, rôle par rôle et boucle par boucle, les phrases à enregistrer avec leur timecode.
- Les raccourcis se changent dans la fenêtre F1 (« Changer un raccourci ») ; ↺ remet celui d'origine.

Rythmeo 0.8.0

- Page ↑ et Page ↓ avancent d'une seconde (avec Maj : dix secondes), à la cadence réelle du film.
- Molette : seule, une image ; avec Ctrl, le zoom ; avec Maj, une seconde.
- Ctrl + glisser déplace une phrase entière, sans dépasser ses voisines ; un seul Ctrl + Z la remet en place.
- Un signe ou une phrase lâché près d'un changement de plan s'y colle ; Alt l'en empêche.
- Maj + K réécoute la phrase une fois, avec l'élan d'enregistrement avant.
- Dans la fenêtre des rôles, les chiffres 1 à 9 choisissent un rôle.
- Le script se filtre par rôle, par phrases sans texte ou par phrases sans voix gardée.
- Fichiers récents : le nom vient d'abord, son dossier ensuite ; un fichier introuvable est grisé.

Rythmeo 0.7.0

- Enregistrement des voix (menu Voix) : micro au choix, décompte, élan, prises par phrase ou par boucle, calage automatique et au millième de seconde.
- Les prises se gardent dans un fichier `.prises` à côté du document, avec une copie de secours sur l'ordinateur ; une prise interrompue est retrouvée.
- Contrôle du son de chaque prise : saturé, trop faible, presque vide, bruit de fond.
- Export des voix en WAV horodatés, un par rôle, et maquette vidéo.
- La lecture continue quand le fichier audio associé est plus court que le film.
- Le son revient tout seul quand la sortie audio s'arrête ou change (casque branché, carte son réglée…) ; il fallait relancer Rythmeo.
- Liaison facultative avec un compte DDD (menu DDD), avec une offre Studio, Pro ou Bêta Studio. Sans elle, rien n'est échangé avec DDD.
- Envoi d'une vidéo et de sa détection dans un projet DDD ; après une coupure, l'envoi reprend où il en était.
- Traitements sur DDD : séparation de la voix et du fond, transcription, rires et souffles, proposés comme phrases ou pistes à écouter.
- Analyse d'une prise par DDD, seulement avec l'accord de son comédien, qui peut le retirer à tout moment.

Rythmeo 0.6.0

- Le retard de la carte son est compensé ; un réglage s'y ajoute pour un casque Bluetooth (Préférences).
- La recherche de mises à jour demande d'abord l'accord.
- Statistiques par rôle (lignage, boucles, temps de parole), à copier ou enregistrer en CSV.
- La vérification (F4) signale aussi les textes trop rapides, les phrases simultanées d'un même rôle, celles hors boucle et les rôles muets.

Rythmeo 0.5.0

- Page pour tablettes et téléphones sur le réseau local (Affichage > Tablettes).
- Recherche des mises à jour, et installation après accord (Aide > Rechercher une mise à jour).
- Version macOS expérimentale (Apple Silicon et Intel).

Rythmeo 0.4.0

- Import de sous-titres SRT, ASS, SSA et VTT, ou contenus dans une vidéo (Fichier > Importer > Sous-titres, ou glisser-déposer).
- Écran comédien en plein écran sur un autre moniteur, avec rôle mis en avant (Affichage > Écran comédien).
- Rechercher et remplacer (Ctrl + H), en gardant les signes accrochés à leurs lettres.

Rythmeo 0.3.0

- Lecture en boucle d'une phrase ou d'une boucle (K).
- Forme d'onde du son sous la bande (Affichage > Forme d'onde).
- L'ouverture d'une vidéo ne fige plus l'interface.
- Historique de 500 étapes, bien plus économe en mémoire ; affichage 1080p plus fluide.
- Après un plantage, le travail en cours est gardé comme sauvegarde automatique.
- Les sauvegardes automatiques se limitent aux 30 dernières par document.

Rythmeo 0.2.0

L'application s'appelle désormais Rythmeo. Réglages et sauvegardes automatiques de la version 0.1.0 sont repris.
Rythmeo est un logiciel libre sous licence GNU GPL version 3.

0.1.0 (publiée sous le nom « Cappella Rust »)

Première version : réécriture de Cappella 3.7.
- Lecture et écriture DetX, import .det (non vérifié sur un vrai fichier).
- Réactions maintenues, rôle demandé à la création, navette au clavier.
- Association des fichiers .detx dans Windows et icône de l'exécutable.
- Installateur Windows avec FFmpeg inclus.
- Tous les formats vidéo et audio lus par FFmpeg, avec copie de travail pour les vidéos difficiles.
- Choix de la piste audio, fichiers audio seuls, rotation et pixels non carrés.
- Corrige un décalage d'une image à certaines positions avec les AVI.
- Historique complet, export SRT, thèmes clair et sombre.
