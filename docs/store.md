# Fiche du Microsoft Store

Textes à copier dans Partner Center. Les captures se font avec
`RYTHMEO_SHOTS=dossier cargo test -p rythmeo-app store_shots -- --ignored` (1920 × 1080, scène inventée).

## Réglages de la soumission

| Champ | Valeur |
|---|---|
| Prix | Gratuit |
| Catégorie | Photo et vidéo |
| Informations personnelles collectées ou transmises | Oui : avec la liaison facultative à DDD (compte, son, vidéo, voix) |
| Politique de confidentialité | https://github.com/fongkhan/Rythmeo#confidentialité |
| Site et assistance | https://github.com/fongkhan/Rythmeo |
| Dépend de pilotes ou services NT non Microsoft | Non |
| Langue | Français |
| Conditions de licence supplémentaires | GPL-3.0 : https://www.gnu.org/licenses/gpl-3.0.html |

Le questionnaire de classification par âge se remplit d'après l'application : aucun contenu fourni, aucun achat dans l'application, aucun échange entre utilisateurs dans l'application.
La liaison avec DDD demande une offre qui se prend sur le site de DDD : le dire si le questionnaire le demande.

À vérifier avant la soumission : la règle du Store sur un achat fait hors de lui, et un compte DDD d'essai pour la certification (à créer hors d'ici).

Justification de `runFullTrust` (Options de soumission) :

> Rythmeo is a classic Win32 desktop application (Rust) for dubbing text detection. It needs runFullTrust because it runs as a
> medium integrity desktop process: it launches the bundled FFmpeg executables to decode the video and audio files chosen by the
> user, reads and writes the user's project files, and can, only when the user asks, share the rhythmo band with tablets on the
> local network. It records the dubbing voice from the microphone only
> while the user keeps the voice panel open. Only when the
> user signs in to an optional DDD account (https://doing-dumb-dubs.com), it sends the files the user chooses to that site.
> It needs no elevation, installs no driver or service, and contains no advertising or analytics. Source code: https://github.com/fongkhan/Rythmeo

Notes pour la certification :

> No account is needed. Start Rythmeo, then drag any video file onto the window to open it. The band is edited below the
> picture. The interface is in French. The optional tablet sharing (Affichage > Tablettes) may show the Windows firewall
> prompt; the app works without it. The DDD menu is optional too: it links to a DDD account with a paid plan, opened in the
> browser, and every other feature works without it. A voice take is sent for analysis only with the consent of the actor.

## Description courte

Détection et bande rythmo pour le doublage : calez le texte sur l'image, préparez les boucles et faites-la défiler devant les comédiens.

## Description

Rythmeo sert à préparer et à lire une bande rythmo, le texte défilant utilisé en doublage.

Ouvrez une vidéo, posez les ouvertures, les fermetures et les labiales, écrivez le texte : il s'étire pour suivre les lèvres. Attribuez les rôles, découpez en boucles, vérifiez le travail, puis faites défiler la bande pour l'enregistrement.

Rythmeo lit et écrit le format DetX. Il est libre, gratuit et sans publicité. Il fonctionne sans compte et sans connexion.

La liaison avec DDD (doing-dumb-dubs.com) est facultative et demande l'une de ses offres Studio, Pro ou Bêta Studio. Ce qui part vers DDD :
- pour un traitement, l'audio du film, sous un nom neutre et sans métadonnées ;
- pour un envoi, la détection et la vidéo : la vidéo part telle quelle, avec ses métadonnées (dont son timecode) ; si DDD ne reçoit pas son format, ou si elle porte une pièce jointe, seuls partent l'image, le son et le timecode ;
- pour une analyse, le son et le texte des lignes de la prise, sous un nom neutre et sans métadonnées, avec l'accord du comédien, qui peut le retirer à tout moment.

DDD garde un envoi prêt 6 h, un résultat 72 h, une vidéo tant qu'elle reste dans le projet, et une prise analysée pas du tout. Les réglages, les prises et les résultats restent sur votre disque ; les jetons de connexion, dans le trousseau du système.

## Fonctionnalités

- Détection au clavier, image par image
- Lecture et écriture des fichiers DetX, lecture des anciens fichiers .det
- Vidéos et sons dans les formats que FFmpeg sait décoder
- Quatre pistes, rôles avec couleur et photo, boucles et changements de plan
- Forme d'onde du son et lecture en boucle
- Import de sous-titres SRT, ASS, SSA et VTT
- Écran comédien en plein écran sur un second moniteur
- Partage de la bande avec des tablettes du réseau local
- Enregistrement des voix : prises, calage, contrôle du son, export en WAV et vidéo doublée, avec ou sans la bande
- Export de sous-titres SRT et ASS, de scripts par rôle et de tableaux pour tableur
- Liaison facultative avec DDD : envoi de la détection, séparation voix et fond, transcription, analyse des prises
- Statistiques par rôle : lignage, boucles, temps de parole
- Vérification du travail et sauvegardes automatiques

## Nouveautés de cette version

- Export de la vidéo complet : doublage, son d'origine, voix seules, sous-titres, bande rythmo, format vertical ou carré
- Voix libre : enregistrer sans phrase, à partir de la tête de lecture
- Texte de la bande à la souris, plusieurs phrases modifiées à la fois, phrases scindées et réunies
- Style de la bande : fond, barre de lecture et quatre styles tout faits
- Correcteur d'orthographe et lecture à voix haute de l'ordinateur
- Répétition, réécoute des prises, texte VO et note pour chaque phrase
- Suivi d'un timecode LTC ou MTC, et d'un nouveau montage
- Accueil, vue d'ensemble du film et barre de signes

## Légendes des captures

1. La bande rythmo sous l'image, avec la liste des répliques
2. Lignage, boucles et temps de parole de chaque rôle
3. Rechercher et remplacer sans perdre le calage
4. Les rôles du film
5. Enregistrer les voix, prise après prise
