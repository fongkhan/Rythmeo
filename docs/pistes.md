# Pistes d'amélioration

Classées par intérêt pour le travail de doublage, avec une idée de l'effort (S : un jour, M : quelques jours, L : davantage).

## À vérifier avant tout

- Rouvrir dans Cappella 3.7 un fichier enregistré par Rythmeo.
- Importer un vrai `.det`.
- Comparer le lignage et le RTF à ceux de l'original sur un même projet.

## Gagner du temps à la détection

| Piste | Intérêt | Effort |
|---|---|---|
| Raccourcis clavier modifiables | Habitudes d'autres logiciels, claviers sans pavé numérique | M |
| Découpage automatique des silences | Proposer des débuts et fins de phrase à partir de la forme d'onde | M |
| Transcription locale (Whisper) | Première version du texte original, sans envoyer le son en ligne | L |
| Pré-placement des labiales depuis le texte | Proposer les m, b, p et f, v à confirmer | L |

## Écrire et vérifier

| Piste | Intérêt | Effort |
|---|---|---|
| Deux textes par phrase (VO et VF) | Adapter en gardant la VO sous les yeux ; format à étendre sans gêner DetX | L |
| Correcteur orthographique | Relecture | M |

## Enregistrer et livrer

| Piste | Intérêt | Effort |
|---|---|---|
| Enregistrement du micro par boucle | Faire une maquette | L |
| Synchronisation externe (MTC ou LTC) | Suivre Pro Tools ou Reaper en studio | L |
| Export vidéo avec la bande incrustée | Envoyer une maquette à un client | M |
| Exports PDF et ASS | Livrables courants | M |

## Application

| Piste | Intérêt | Effort |
|---|---|---|
| Microsoft Store ou signature | Plus d'avertissement SmartScreen : voir [signature.md](signature.md) | S, démarche à faire |
| Interface en anglais | Toucher d'autres studios | M |
| Accessibilité | Lecteur d'écran sur la bande et la liste des phrases | M |
| Décodage matériel | Copies de travail et 4K plus rapides | M |

## Autres plateformes

| Plateforme | Ce qui convient | Ce qui bloque | Effort |
|---|---|---|---|
| macOS | Code adapté, `.dmg` construit par l'action GitHub | Essai par une personne sur un vrai Mac, signature et notarisation Apple (99 $/an) | S |
| Linux | Idem | FFmpeg de la distribution, paquet AppImage ou Flatpak | M |
| Android | Interface annoncée par eframe, cœur réutilisable | Boîtes de fichiers absentes (rfd), FFmpeg lancé comme programme séparé, aucune commande tactile | L |
| iOS, iPadOS | Cœur réutilisable | Interface non prévue par eframe, lancer un programme séparé est interdit, GPL et App Store difficiles à concilier | L |

Sur Android et iPad, la page pour tablettes (Affichage > Tablettes) tient lieu d'application, en lecture seule.
