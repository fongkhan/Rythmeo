# Avertissement SmartScreen et signature

Windows affiche « Windows a protégé votre ordinateur » devant un programme dont il ne connaît ni l'éditeur ni le fichier.
D'après [Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) (mai 2026), un fichier non signé
repart de zéro à chaque version, une signature seule n'évite pas l'avertissement au début, même avec un certificat EV,
et il n'existe pas de demande à faire pour l'accélérer. Seul le Microsoft Store le supprime tout de suite.

| Solution | Coût | Effet |
|---|---|---|
| Microsoft Store, paquet MSIX | gratuit pour une personne | aucun avertissement, mises à jour par le Store |
| [SignPath Foundation](https://signpath.org/terms), pour les logiciels libres | gratuit, sur dossier | l'éditeur affiché est SignPath Foundation ; la réputation se garde d'une version à l'autre |
| Azure Artifact Signing | environ 10 $ par mois | organisations de l'Union européenne ; particuliers des États-Unis et du Canada seulement |
| Certificat OV | 150 à 300 $ par an | identité du titulaire affichée ; réputation à construire |
| Certificat auto-signé | gratuit | aucun effet |

## Microsoft Store

Le nom « Rythmeo » est réservé (identifiant 9PFPLVXG7SSK). Pour chaque version :

1. Construire le paquet, dans cet ordre :

   ```powershell
   powershell -ExecutionPolicy Bypass -File installer/build.ps1
   powershell -ExecutionPolicy Bypass -File installer/msix.ps1
   ```

2. Publier d'abord la même version sur GitHub : la GPL demande que les sources correspondent.
3. Envoyer `dist/Rythmeo-x.y.z.msix` dans Partner Center, avec la fiche de [store.md](store.md). Le Store signe le paquet.

Le Store refuse une version commençant par 0 : 0.6.0 y porte le numéro 1.6.0.0.

## SignPath Foundation

Déjà remplies : licence libre, dépôt public, constructions automatiques depuis les sources, versions publiées, désinstallation, confidentialité.
Restent : double authentification du compte GitHub, dossier à déposer sur <https://signpath.org>, puis, une fois accepté,
la page « Code signing policy » demandée et l'étape de signature dans l'action GitHub. Chaque version est approuvée à la main.
FFmpeg n'est pas signé avec ce certificat : il n'est pas construit par ce projet.

Aucune clé ni certificat ne doit entrer dans le dépôt.
