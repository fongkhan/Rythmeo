# Rythmeo

Logiciel de détection et de bande rythmo pour le doublage, compatible avec les fichiers `.detx`.
Réécriture indépendante de Cappella 3.7 (Chinkel S. A., 2011), sans code, icônes ni images d'origine.

## Installer

Lancer `Rythmeo-Setup-x.y.z.exe` : FFmpeg est inclus, rien d'autre n'est nécessaire (Windows 10 ou 11, 64 bits).
L'installation se fait sans droits administrateur et ne touche pas à l'ancien Cappella.
Le fichier n'est pas signé : Windows affiche un avertissement SmartScreen, parce qu'il ne connaît ni l'éditeur ni ce fichier récent, et non parce
qu'il y a trouvé un danger. Téléchargez-le seulement depuis la [page des versions](https://github.com/fongkhan/Rythmeo/releases), comparez son empreinte à celle de la page
(`Get-FileHash Rythmeo-Setup-x.y.z.exe`), puis choisissez « Informations complémentaires » et « Exécuter quand même ».
Le chemin vers une version sans avertissement est décrit dans [docs/signature.md](docs/signature.md).

### macOS (expérimental)

Ouvrir `Rythmeo-x.y.z-macOS-….dmg` (macOS 11 ou plus récent ; `Apple-Silicon` pour les puces M, `Intel` sinon) et glisser Rythmeo dans Applications.
L'application n'est pas signée par Apple : au premier lancement, macOS la refuse. Il faut alors l'autoriser dans
Réglages Système > Confidentialité et sécurité > « Ouvrir quand même ».
Cmd remplace Ctrl et Option remplace Alt ; remplacer est en Cmd + Option + F. Les chiffres se tapent avec ou sans pavé numérique.
F11 et les touches de fonction peuvent être réservées par le système (Réglages Système > Clavier).

## Tablettes

Affichage > Tablettes > « Partager sur le réseau local » affiche une adresse et un code QR : la bande et l'image s'ouvrent, en lecture seule,
dans le navigateur d'une tablette ou d'un téléphone du même réseau. Rien ne passe par Internet ; l'adresse contient un code qui change à chaque partage.
La liaison n'est pas chiffrée (HTTP) : à réserver à un réseau de confiance.

## Mises à jour

Avec votre accord, demandé au premier lancement, Rythmeo demande une fois par jour à GitHub le numéro de la dernière version
(réglable dans les préférences).
La version du Microsoft Store ne fait pas cette recherche : le Store la met à jour.
Rien n'est téléchargé sans accord. L'installateur reçu n'est lancé que si son empreinte SHA-256 est celle publiée par GitHub.

## Confidentialité

Rythmeo n'envoie aucune information à d'autres ordinateurs, sauf demande de la personne qui l'utilise : recherche de mises à jour sur GitHub (après accord),
partage avec les tablettes du réseau local, ouverture d'une page web. Il ne contient ni publicité ni mesure d'audience.

## Vidéo et son

Tout ce que FFmpeg sait décoder s'ouvre (menu ou glisser-déposer), y compris un fichier audio seul.
Si un format ne permet pas d'aller exactement à une image (flux sans index, cadence variable…), Rythmeo prépare une copie de travail
dans `%LOCALAPPDATA%\Rythmeo\Videos` (`~/Library/Caches/Rythmeo/Videos` sur macOS). L'original n'est pas modifié ; les copies inutilisées depuis 60 jours sont supprimées.
Les fichiers protégés (DRM) ne sont pas lisibles.

## Développer

Pour lancer depuis les sources, il faut FFmpeg dans le PATH, dans un dossier `ffmpeg` à côté de l'exécutable,
ou dans le dossier indiqué par `RYTHMEO_FFMPEG`.

```powershell
cargo run --release
```

Construire l'installateur dans `dist` (Rust et [Inno Setup 6](https://jrsoftware.org/isinfo.php) ; FFmpeg est téléchargé et vérifié une fois) :

```powershell
powershell -ExecutionPolicy Bypass -File installer/build.ps1
```

Sur un Mac, l'application et son image disque (FFmpeg est construit depuis ses sources, une fois) :

```sh
brew install meson ninja nasm pkgconf
bash installer/macos.sh
```

L'action GitHub `build.yml` (dépôts publics seulement) lance les tests avec le FFmpeg livré, construit le setup et l'essaie (`installer/test.ps1`).
Pousser une étiquette `v0.6.0` (égale à la version de `Cargo.toml`) prépare une version en brouillon, à relire puis à publier.
Les idées à venir sont dans [docs/pistes.md](docs/pistes.md).

## Associer les fichiers `.detx`

Édition > Préférences > « Associer à Rythmeo », ou en ligne de commande :

```powershell
target/release/rythmeo.exe --associer
```

`--dissocier` (ou « Retirer ») remet l'état précédent. Tout se fait pour le compte courant, sans droits administrateur.
Si un autre programme a déjà été choisi pour les `.detx`, Windows interdit de le remplacer automatiquement :
Rythmeo ouvre alors la page des applications par défaut, où il suffit de le choisir. Déplacer l'exécutable demande de refaire l'association.

## Organisation

| Crate | Rôle |
|---|---|
| `rythmeo-core` | Modèle, DetX, `.det`, édition, vérification, exports. Sans interface ni vidéo, entièrement testé. |
| `rythmeo-media` | Décodage vidéo à l'image près, copies de travail (`source.rs`), son, détection de plans (FFmpeg en processus externe, cpal). |
| `rythmeo-app` | Interface egui : `command.rs` (raccourcis), `rythmo.rs` (bande), `dialogs.rs`, `files.rs`, `app.rs`. |

Pour ajouter une commande : une variante dans `Cmd`, son exécution dans `App::run`, une entrée de menu dans `views.rs`.

## Tester

```powershell
cargo test --workspace
```

Les tests d'interface jouent des scénarios dans la vraie interface, sans fenêtre. `RYTHMEO_SHOTS=dossier` enregistre des captures.

## Par rapport à l'original

Ajouts : 64 bits, plus de QuickTime ni de DirectX 9, historique complet (annuler/rétablir), un vrai export SRT,
tous les formats lus par FFmpeg, écriture sûre des fichiers,
glisser-déposer, import de sous-titres, rechercher et remplacer, écran comédien en plein écran, thèmes clair et sombre.

Absents :

- machine Orphée (boîtier FTDI) et mise à jour par `cappella.tv` ;
- touches Pause et Ctrl + * (remplacée par Ctrl + M), que l'interface ne reçoit pas ;

« Audio > Enregistrer », « Importer > Détection » et Ctrl + 0 à 9 figuraient dans l'original sans y être branchés
(fonction vide ou absente) ; seul l'import de détection a été réalisé ici.

À confirmer :

- **DetX** : un projet réel de Cappella 3.7 est relu et réécrit à l'identique ; un fichier d'ici n'a pas encore été rouvert dans l'original.
- **`.det`** : structure reconstituée, jamais confrontée à un vrai fichier.
- **Lignage** : 50 caractères par ligne comme l'original, dont les exceptions de comptage ne sont pas reproduites.
- **RTF** : mêmes sections, mise en page redessinée.
- **Détection de plans** : algorithme propre à cette version.

Le détail du format est dans [docs/format-detx.md](docs/format-detx.md).

## Licence

Rythmeo est un logiciel libre, distribué sous la [licence publique générale GNU, version 3](LICENSE), sans aucune garantie.
Les bibliothèques liées gardent leurs licences, reproduites dans [THIRD-PARTY.txt](THIRD-PARTY.txt) (régénéré par `python tools/licences.py`).
FFmpeg, livré avec l'installateur, est un programme séparé sous licence LGPL.

Rythmeo n'est ni édité ni soutenu par Chinkel S. A. « Cappella » n'est cité que pour désigner le logiciel dont Rythmeo lit les fichiers.
