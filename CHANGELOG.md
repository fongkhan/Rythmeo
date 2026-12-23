Prochaine version

- Suivi d'un timecode : sans son, la lecture part juste avec la station, sans retard ni avance.
- Mac : le correcteur d'orthographe attend que macOS soit prêt avant de dire qu'une phrase est sans faute.

Rythmeo 0.12.0

- Exporter la vidéo (Fichier > Exporter > Vidéo) remplace la maquette. Au choix : piste de doublage avec le volume du film sous les voix, son d'origine, voix seules ; sous-titres de la bande à activer dans le lecteur, dans l'image ou en fichier SRT ; bande rythmo qui défile sous l'image ou dessus ; timecode dans l'image ; taille, qualité ou ProRes ; tout le film, une boucle ou un passage. Format vertical 9:16 ou carré, décompte avant le film, et aperçu de l'image dans la boîte.
- Style de la bande (Préférences > Bande rythmo) : couleur du fond, couleur, épaisseur et place de la barre de lecture, avec quatre styles tout faits. Il vaut aussi pour l'écran comédien et la vidéo exportée.
- Scinder une phrase à la tête de lecture, ou au curseur pendant la saisie (Ctrl + Maj + K), et la réunir avec la suivante (Ctrl + Alt + K).
- Script : un fichier par rôle en une fois. Croisillé pour tableur. Sous-titres ASS à la couleur des rôles.
- Un export en cours se voit et s'annule depuis la barre du bas.
- L'écran comédien suit l'apparence claire ou sombre, et les phrases des autres rôles y restent lisibles.
- Un retour à la ligne se montre par « ¶ » sur la bande, au lieu d'un carré ; l'écran comédien n'en montre rien.
- Quand le suivi d'un timecode n'accroche pas, SYNCHRO dit si l'entrée est muette ou si le son reçu n'est pas du LTC.
- Voix libre : enregistrer sans phrase ni boucle, à partir de la tête de lecture et jusqu'à ce qu'on arrête (Voix > Enregistrer une voix libre, ou « librement » dans le panneau Voix). Un rôle peut lui être donné.
- Le texte de la bande se travaille à la souris : clic pour placer le curseur, glisser pour sélectionner, double-clic pour prendre un mot.
- Pendant la saisie, Ctrl + Z annule mot par mot, et Ctrl + Retour arrière efface un mot.
- Plusieurs phrases à la fois : Ctrl + clic ou Maj + clic dans la liste, ou Ctrl + A, puis rôle, piste, décalage, voix off ou suppression en une fois.
- La bande défile quand on tire un signe ou une phrase contre son bord.
- La liste des phrases se filtre aussi par texte, VO ou note.
- Supprimer une phrase ne demande plus de confirmation : Ctrl + Z la rend.
- Après un export, un lien « Ouvrir » à côté du message remplace la question.
- Un projet et sa vidéo se déposent ensemble dans la fenêtre ; les boîtes de choix de fichier partent du dossier du projet.
- Un clic sur le grand timecode ouvre « Aller au timecode ».
- Préférences en onglets, menu Contrôle plus court, boutons plus grands, écran sombre à la place de la mire sans vidéo.
- Fichiers mieux protégés d'une coupure de courant ; la phrase en cours de saisie est comprise dans la sauvegarde automatique.
- Lire un son, une vidéo à convertir ou les sous-titres d'une vidéo ne fige plus la fenêtre.

- Rythmeo existe aussi pour Linux : paquet .deb (Ubuntu 22.04, Debian 12 et suivants) et Flatpak.
- Les mots inconnus sont soulignés avec le correcteur de l'ordinateur ; un clic droit propose des corrections. Vérifier (F4) les liste.
- Ctrl + T lit la phrase courante avec la voix de l'ordinateur ; sous Windows, par la sortie choisie dans Rythmeo.
- Ctrl + K retrouve et lance n'importe quelle commande par son nom.
- Rythmeo suit les réglages d'accessibilité de l'ordinateur : contraste élevé, animations réduites, taille du texte. L'apparence claire ou sombre peut aussi le suivre (Préférences).
- Le contraste renforcé vaut pour toute la fenêtre, plus seulement pour la bande.
- L'écran reste allumé pendant la lecture et l'enregistrement ; la fin d'un long export se signale dans la barre des tâches.
- Les projets apparaissent dans les documents récents de Windows et de macOS, et Fichier > Montrer dans l'Explorateur retrouve le dernier fichier enregistré ou exporté.
- Si la sortie son ne répond pas, l'image avance quand même et un message le dit.
- Lecteur d'écran : la bande dit la phrase courante, son rôle, sa VO et sa note ; la liste et les messages sont lus aussi.
- Import et export TTAL, le format d'échange de Netflix (Fichier > Importer, Fichier > Exporter).
- Suivre un timecode externe, LTC ou MTC : Rythmeo lit et s'arrête avec la station audio (menu Contrôle).
- Suivre un nouveau montage : Rythmeo compare le son des deux vidéos et déplace les phrases avec leur scène (menu Outils).
- Répéter (Ctrl + Maj + P) fait défiler une phrase ou une boucle sans enregistrer, avec la VO, la VI ou sans le film ; Réécouter (Ctrl + Maj + L) fait entendre la prise retenue.
- Répétition, prise et réécoute ont chacune leur cadre de couleur et leur mot, sur l'image et l'écran comédien.
- L'écran comédien annonce la réplique suivante, et dans combien de secondes.
- Une prise dont le texte a changé depuis est signalée « à refaire » et compte dans le reste à faire ; on peut aussi la garder telle quelle.
- Plan de séance pour tableur, et durée estimée par rôle.
- La sortie son se choisit dans les préférences.
- Une phrase trop rapide à dire se signale sur la bande, avec son débit.
- Ctrl + J et Ctrl + L font entendre la demi-seconde d'avant ou d'après, puis la tête revient à sa place.
- Maj + Entrée valide le texte et ouvre la phrase suivante.
- Note et texte VO pour chaque phrase (Ctrl + I), visibles sur la bande et dans la liste ; le filtre « Avec une note » les retrouve.
- Des sous-titres peuvent remplir le texte VO des phrases déjà posées.

- Accueil : ouvrir une vidéo, un projet ou un fichier récent d'un clic.
- Vue d'ensemble du film au-dessus de la bande ; un clic y va (Affichage > Vue d'ensemble).
- Barre de signes : chaque signe avec son dessin et sa touche (Affichage > Barre de signes).
- Un message reste affiché jusqu'au prochain geste ; un clic sur « Messages » montre les derniers.
- Textes plus lisibles partout, surtout les explications des boîtes de dialogue.
- Nouveaux menus Phrase et Outils, sortis du menu Édition ; les raccourcis ne changent pas.
- Lien pour créer un compte DDD, dans la fenêtre de connexion.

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
