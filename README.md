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

### Linux

Ubuntu 22.04, Debian 12 et leurs suivantes, 64 bits : `sudo apt install ./rythmeo_x.y.z_amd64.deb`. FFmpeg vient de la distribution.
Ailleurs (Fedora, Arch, openSUSE…) : `flatpak install --user rythmeo_x.y.z_x86_64.flatpak`. FFmpeg et le dictionnaire français y sont déjà ; la lecture à voix haute, non.
Rythmeo ne sait pas encore placer l'écran comédien sur un second écran sous Linux : il s'ouvre dans une fenêtre, à déplacer soi-même.

## Tablettes

Affichage > Tablettes > « Partager sur le réseau local » affiche une adresse et un code QR : la bande et l'image s'ouvrent, en lecture seule,
dans le navigateur d'une tablette ou d'un téléphone du même réseau. Rien ne passe par Internet ; l'adresse contient un code qui change à chaque partage.
La liaison n'est pas chiffrée (HTTP) : à réserver à un réseau de confiance.

## Mises à jour

Avec votre accord, demandé au premier lancement, Rythmeo demande une fois par jour à GitHub le numéro de la dernière version
(réglable dans les préférences).
La version du Microsoft Store ne fait pas cette recherche : le Store la met à jour.
Rien n'est téléchargé sans accord. L'installateur reçu n'est lancé que si son empreinte SHA-256 est celle publiée par GitHub.

## Enregistrer les voix

Voix > Enregistrement des voix ouvre le panneau et le micro ; le fermer ferme le micro. Placez-vous sur une phrase (ou dans une boucle),
puis Ctrl + Maj + R : après le décompte, la bande défile deux secondes avant la phrase et la prise s'arrête seule. Échap l'arrête avant.
Voix > Enregistrer une voix libre n'a besoin d'aucune phrase : la prise part de la tête de lecture et dure jusqu'à Échap.
Portez un casque, sinon le micro capte aussi le son du film. Pour entendre le film sans les voix, associez un fichier VI (Fichier).

Les prises sont dans `film.prises`, à côté de `film.detx` : déplacez les deux ensemble. Une copie de secours reste dans
`%APPDATA%\Rythmeo\Prises` (`~/Library/Application Support/Rythmeo/Prises` sur macOS) ; elle double la place occupée, environ 0,5 Go par heure de voix.
Voir [docs/prises.md](docs/prises.md).

## Liaison avec DDD (facultative)

Rythmeo fonctionne sans compte et sans connexion. Le menu DDD permet, si vous le voulez, de relier Rythmeo à un compte
[DDD](https://doing-dumb-dubs.com) qui a l'offre Studio, Pro ou Bêta Studio : envoyer une vidéo et sa détection, séparer la voix et le fond,
transcrire, repérer rires et souffles, analyser une prise. Ce qui part, et ce que DDD garde, est décrit ci-dessous.

## Confidentialité

Rythmeo ne contient ni publicité ni mesure d'audience. Il n'échange avec d'autres ordinateurs qu'à votre demande ou avec votre accord :

- recherche de mises à jour sur GitHub, après accord (pas dans la version du Microsoft Store) ;
- partage avec les tablettes du réseau local ;
- ouverture d'une page web ;
- liaison avec DDD, **facultative** : sans elle, rien n'est échangé avec DDD.

Le micro n'est ouvert que pendant que le panneau Voix l'est. Les voix enregistrées restent sur l'ordinateur, sauf les prises à analyser par DDD, décrites ici.

### Ce qui part vers DDD

La liaison d'une version publiée ne parle qu'à `https://doing-dumb-dubs.com`, en https.

| Geste | Ce qui part | Gardé par DDD |
|---|---|---|
| Se connecter | la version de Rythmeo et le système ; le mot de passe se tape dans le navigateur, jamais dans Rythmeo | la session : 14 jours sans usage, 30 au plus |
| Envoyer vers DDD | la vidéo part telle quelle, avec ses métadonnées (dont son timecode), sous un nom neutre ; puis la détection | une vidéo, tant qu'elle reste dans le projet |
| Traitements DDD | l'audio du film, sous un nom neutre et sans métadonnées | l'audio, jusqu'à la fin du traitement ; un résultat, 72 h |
| Analyser une prise | le son des lignes de la prise, sous un nom neutre et sans métadonnées, leur durée et leur texte | une prise analysée, pas du tout |

- Une vidéo que DDD ne reçoit pas (MXF, TS…), ou qui porte une pièce jointe, est d'abord remise en Matroska :
  seuls partent alors l'image, le son et le timecode.
- DDD efface un envoi prêt mais non utilisé au bout de 6 h, et un envoi inachevé au bout de 24 h.
- « Se déconnecter » propose d'effacer aussi les envois et les traitements gardés sur DDD, et les résultats gardés sur l'ordinateur.
  Une vidéo envoyée s'efface sur le site.

### L'accord des comédiens

Analyser une prise demande l'accord du comédien dont c'est la voix : il est demandé à chacun, et gardé par nom sur cet ordinateur.
Chacun peut le retirer à tout moment, dans le panneau des voix ou dans Compte DDD ; ses prises ne partent plus.
L'analyse d'office des prises retenues est coupée au départ. Une fois cochée, elle ne concerne que les comédiens qui ont donné leur accord.

### Ce qui reste sur le disque

Dans `%APPDATA%\Rythmeo` et `%LOCALAPPDATA%\Rythmeo\DDD` (`~/Library/Application Support/Rythmeo` et `~/Library/Caches/Rythmeo/DDD` sur macOS) :

- les réglages, avec le nom du compte DDD et le nom des comédiens d'accord ;
- les vidéos déjà envoyées et leur lien avec DDD, les envois et demandes à reprendre, avec l'emplacement des fichiers ;
- les résultats des traitements ;
- dans la base `.prises` du film et sa copie : les voix, leur analyse et le nom du comédien.

Les jetons de connexion sont dans le trousseau du système, et « Se déconnecter » les efface. Le mot de passe n'est nulle part.
La désinstallation de la version de l'installateur laisse les réglages, les prises, les sauvegardes, les résultats de DDD et les jetons :
déconnectez-vous d'abord, puis effacez dans ces dossiers ce que vous ne voulez plus garder (ils contiennent aussi une copie des voix).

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
| `rythmeo-ddd` | Liaison facultative avec DDD : connexion, envois, traitements (curl du système). |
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
