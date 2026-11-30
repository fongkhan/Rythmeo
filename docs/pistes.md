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
| Vérifications supplémentaires | Débit trop rapide, chevauchements, phrases hors boucle, rôles inutilisés | S |
| Correcteur orthographique | Relecture | M |
| Statistiques par rôle | Lignage, durée et boucles à l'écran | S |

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
| Signature du setup | Plus d'avertissement SmartScreen | S, payant |
| Interface en anglais | Toucher d'autres studios | M |
| Mise à jour proposée dans l'application | Après accord de l'utilisateur seulement | S |
| Accessibilité | Lecteur d'écran sur la bande et la liste des phrases | M |
| Décodage matériel | Copies de travail et 4K plus rapides | M |
| Compensation de la latence de la carte son | Calage au plus juste avec une carte lente ou Bluetooth | S |

## Autres plateformes

| Plateforme | Ce qui convient | Ce qui bloque | Effort |
|---|---|---|---|
| macOS | Interface, son et boîtes de fichiers prévus par les bibliothèques ; parties Windows isolées | FFmpeg à fournir, paquet `.app`, raccourcis sans pavé numérique, signature et notarisation Apple (99 $/an) | M |
| Linux | Idem | FFmpeg de la distribution, paquet AppImage ou Flatpak | M |
| Android | Interface annoncée par eframe, cœur réutilisable | Boîtes de fichiers absentes (rfd), FFmpeg lancé comme programme séparé, aucune commande tactile | L |
| iOS, iPadOS | Cœur réutilisable | Interface non prévue par eframe, lancer un programme séparé est interdit, GPL et App Store difficiles à concilier | L |

Pour un comédien sur tablette, une page web servie par Rythmeo sur le réseau local (bande et image, en lecture seule)
couvrirait Android et iPad sans application ni magasin.
