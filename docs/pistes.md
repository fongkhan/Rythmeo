# Pistes d'amélioration

Ce qui est déjà livré est dans les notes de version. Classées par intérêt pour le travail de doublage, avec une idée de l'effort (S : un jour, M : quelques jours, L : davantage).

## À vérifier avant tout

- Rouvrir dans Cappella 3.7 un fichier enregistré par Rythmeo.
- Importer un vrai `.det`.
- Comparer le lignage et le RTF à ceux de l'original sur un même projet.

## Gagner du temps à la détection

| Piste | Intérêt | Effort |
|---|---|---|
| Détecteur de parole | Proposer les phrases même sous la musique ; aujourd'hui seul le volume compte | M |
| Pré-placement des labiales depuis le texte | Proposer les m, b, p et f, v à confirmer | L |

## Enregistrer et livrer

| Piste | Intérêt | Effort |
|---|---|---|
| Export PDF | Livrable courant ; le script RTF s'imprime déjà en PDF | M |
| Syllabes calées une à une | Chansons et génériques ; aujourd'hui, on cale par signes accrochés | M |
| Plusieurs vidéos en un seul export | Une version par rôle ou par format sans relancer | S |

## Application

| Piste | Intérêt | Effort |
|---|---|---|
| Microsoft Store ou signature | Plus d'avertissement SmartScreen : voir [signature.md](signature.md) | S, démarche à faire |
| Interface en anglais | Toucher d'autres studios | M |
| Décodage matériel | Copies de travail et 4K plus rapides | M |

## Autres plateformes

| Plateforme | Ce qui convient | Ce qui bloque | Effort |
|---|---|---|---|
| macOS | Code adapté, `.dmg` construit par l'action GitHub | Essai par une personne sur un vrai Mac, signature et notarisation Apple (99 $/an) | S |
| Linux | `.deb` et Flatpak construits et essayés sous écran virtuel | Essai par une personne sur un vrai bureau ; Flathub refuse les manifestes écrits avec une IA et demande une interface en anglais | S |
| Android | Interface annoncée par eframe, cœur réutilisable | Boîtes de fichiers absentes (rfd), FFmpeg lancé comme programme séparé, aucune commande tactile | L |
| iOS, iPadOS | Cœur réutilisable | Interface non prévue par eframe, lancer un programme séparé est interdit, GPL et App Store difficiles à concilier | L |

Sur Android et iPad, la page pour tablettes (Affichage > Tablettes) tient lieu d'application, en lecture seule.
