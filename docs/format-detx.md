# Format DetX

Relevé par analyse statique de Cappella 3.7.0 (Ghidra), puis confronté à un projet réel écrit par Cappella 3.7.0 :
rôles (photos comprises) et corps relus puis réécrits à l'identique, dans le même ordre. Ce projet ne contient ni voix off,
ni signe décroché, ni retour à la ligne, ni `.det`.

## Structure

```
<detx copyright>
  <header>
    <cappella version>            <title> <title2>
    <episode number season title title2>
    <production country diffuser director actors distributor year producer>
    <detector name firstname> <first-author …> <second-author …>   (anciens fichiers : <author>)
    <notes> <summary>
    <videofile timestamp>chemin   <audiofile>chemin
    <last_position timecode track>
  <roles>
    <role id name gender="male|female" color="#RRGGBB" description> <image>base64</image>
  <body>                          éléments triés par timecode
    <loop timecode number> <shot timecode>
    <line role track voice="off" type="reac">
      <lipsync timecode type link="off"> <text> <br>
```

- `track` va de 0 à 3. Les timecodes sont lus dans `tc`, sinon dans `timecode`.
- Types de signe : `in_open in_close out_open out_close mpb fvr weuque a i o neutral` ; un type inconnu devient `neutral`.
- `link="off"` : signe non accroché. Sinon, il est accroché à la frontière de texte où il apparaît.
- Un champ d'en-tête vide n'est pas écrit.
- Les photos sont des JPEG en base64.
- Les timecodes sont toujours à 25 i/s, quelle que soit la vidéo : le lien avec elle est le temps réel. Vérifié sur un projet
  dont la vidéo est à 23,976 i/s : 19 des 21 premiers plans tombent à moins de 1,5 image d'une coupe de l'AVI.
- `88:88:88:88` est le timecode invalide de l'original.
- Une première boucle numérotée 0 devient la boucle 1.
- Positions : des éléments `<bookmark>` contenant `<tc>` et `<label>`. La lecture est attestée, l'emplacement d'écriture non.

## Extensions de cette version

Attributs de `<videofile>` : `fps` et `drop` si la cadence n'est pas 25 i/s, `first_loop` si elle ne vaut pas 1 et qu'il n'y a aucune boucle. L'original ne lit que des attributs nommés ;
il devrait donc les ignorer, ce qui reste à vérifier.

## `.det` (Cappella 1)

Sérialisation MFC petit-boutiste. Chaînes : longueur sur 1 octet, ou `FF` puis 2 octets, en Windows-1252.

```
u32 0x66|0x68   "CRythmo"   u32 0x69   5 chaînes   u32 fps   u32 drop
u32 rôles  u32 lignes  u32 signes   index ignoré : (rôles+lignes)*8 + signes*7
rôle   : u16 0x65|0x66, 2 chaînes (description), nom, R, V, B, sexe, u32, [image si 0x66]
ligne  : u16 0x66, u32 piste, texte, u32 off, u32 rôle, u32 n, n × u32
signe  : u16 0x66, u32 type, u32, u32 image, u32 caractère, u32, u32 ligne
fin    : u32 timestamp, chemin vidéo
```

Types : 0 plan, 1 boucle, 3 in_open, 4 out_open, 5 in_close, 6 out_close, 7 mpb, 8 fvr, 9 weuque, 16 a, 17 i, 18 o, autres neutre.
