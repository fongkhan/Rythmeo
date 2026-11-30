# Fiche du Microsoft Store

Textes à copier dans Partner Center. Les captures se font avec
`RYTHMEO_SHOTS=dossier cargo test -p rythmeo-app store_shots -- --ignored` (1920 × 1080, scène inventée).

## Réglages de la soumission

| Champ | Valeur |
|---|---|
| Prix | Gratuit |
| Catégorie | Photo et vidéo |
| Informations personnelles collectées ou transmises | Non |
| Politique de confidentialité | https://github.com/fongkhan/Rythmeo#confidentialité |
| Site et assistance | https://github.com/fongkhan/Rythmeo |
| Dépend de pilotes ou services NT non Microsoft | Non |
| Langue | Français |
| Conditions de licence supplémentaires | GPL-3.0 : https://www.gnu.org/licenses/gpl-3.0.html |

Le questionnaire de classification par âge se remplit d'après l'application : aucun contenu fourni, aucun achat, aucun échange entre utilisateurs.

Justification de `runFullTrust` (Options de soumission) :

> Rythmeo is a classic Win32 desktop application (Rust) for dubbing text detection. It needs runFullTrust because it runs as a
> medium integrity desktop process: it launches the bundled FFmpeg executables to decode the video and audio files chosen by the
> user, reads and writes the user's project files, and can, only when the user asks, share the rhythmo band with tablets on the
> local network. It needs no elevation, installs no driver or service, and collects no data. Source code: https://github.com/fongkhan/Rythmeo

Notes pour la certification :

> No account is needed. Start Rythmeo, then drag any video file onto the window to open it. The band is edited below the
> picture. The interface is in French. The optional tablet sharing (Affichage > Tablettes) may show the Windows firewall
> prompt; the app works without it.

## Description courte

Détection et bande rythmo pour le doublage : calez le texte sur l'image, préparez les boucles et faites-la défiler devant les comédiens.

## Description

Rythmeo sert à préparer et à lire une bande rythmo, le texte défilant utilisé en doublage.

Ouvrez une vidéo, posez les ouvertures, les fermetures et les labiales, écrivez le texte : il s'étire pour suivre les lèvres. Attribuez les rôles, découpez en boucles, vérifiez le travail, puis faites défiler la bande pour l'enregistrement.

Rythmeo lit et écrit le format DetX. Il est libre, gratuit, sans publicité ni compte, et fonctionne sans connexion.

## Fonctionnalités

- Détection au clavier, image par image
- Lecture et écriture des fichiers DetX, lecture des anciens fichiers .det
- Vidéos et sons dans les formats que FFmpeg sait décoder
- Quatre pistes, rôles avec couleur et photo, boucles et changements de plan
- Forme d'onde du son et lecture en boucle
- Import de sous-titres SRT, ASS, SSA et VTT
- Écran comédien en plein écran sur un second moniteur
- Partage de la bande avec des tablettes du réseau local
- Statistiques par rôle : lignage, boucles, temps de parole
- Vérification du travail et sauvegardes automatiques

## Nouveautés de cette version

Première version sur le Microsoft Store.

## Légendes des captures

1. La bande rythmo sous l'image, avec la liste des répliques
2. Lignage, boucles et temps de parole de chaque rôle
3. Rechercher et remplacer sans perdre le calage
4. Les rôles du film
