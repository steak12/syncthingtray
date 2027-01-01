# DESIGN.md — Syncthing Tray (Windows, Rust)

Système visuel de l'interface de bureau native Windows du dossier `syncthingtray-rs/`
(egui/eframe 0.38). Ce document est la référence normative : il décrit les rôles, les
valeurs fermées et les règles Windows à appliquer. Les écarts connus avec le code sont
listés dans « Écarts ».

- **Unités** : pixels logiques egui (DIP à 96 ppp). Windows applique la mise à l'échelle de
  l'écran (100 %, 125 %, 150 %, 200 %).
- **Portée** : Windows 10 et Windows 11. Le même code prévoit Linux et Android, mais Windows
  est la référence de ce document.
- **Statut des valeurs** : les valeurs déjà codées citent leur token ou leur source. Une
  valeur marquée « cible » est une décision de ce document, pas encore appliquée partout
  dans le code (voir « Écarts »).
- **Rendu réel** : aucun écran n'a été inspecté dans l'environnement de rédaction. Les
  valeurs viennent du code. La vérification visuelle se fait sur Windows (voir « Vérification
  sur Windows »).

## Direction

- **Concept** : outil de bureau dense et calme, inspiré des captures de référence. En clair :
  fond très clair bleu-gris, cartes blanches arrondies, accent bleu, tuiles d'icônes pastel,
  barre latérale fixe de 216 px. En sombre : même structure, surfaces neutres presque
  noires, cartes légèrement plus claires, accent clair.
- **Qualités visées** : lisible, sobre, groupé par cartes, état repérable au premier coup
  d'œil sans dépendre de la couleur seule.
- **Anti-qualités** : surcharge décorative, ombres sur chaque survol, coins arrondis partout,
  animations gratuites, aspect de page web dans une fenêtre de bureau.
- **Signature visuelle** : la carte d'état principale (pastille d'état colorée, titre
  `heading`, sous-titre) et les tuiles d'icônes pastel. Le reste de l'écran reste calme.
- **Retenue** : une carte regroupe un contenu réel. Une carte ne contient pas d'autre carte.
- **Caractère du mouvement** : appareil de bureau sobre. La réponse au survol, à l'appui et
  au focus est immédiate. Seul l'interrupteur déplace son bouton (0,2 s). Aucun mouvement au
  repos, sauf un indicateur de chargement pendant une opération réelle.
- **Posture Windows** : barre de titre et commandes système natives, police Segoe UI,
  thème clair/sombre/système, souris et clavier d'abord, aucune animation de fenêtre ajoutée
  par l'application.

## Références visuelles

Les captures fournies montrent deux applications tierces. Elles servent uniquement de modèle
de design et d'interface. Les textes, les données, les fonctionnalités, les marques et les
logos de ces applications ne sont pas repris.

### Écrans clairs (référence principale)

- Fond de fenêtre bleu-gris très clair, sans dégradé ni décor.
- Barre latérale de 216 px : logo et nom de l'application, grand bouton blanc arrondi en haut
  (action principale de la barre, avec une ombre douce), puis navigation icône + libellé.
  L'élément actif est dans une pastille bleu pâle arrondie ; les autres sont en texte atténué.
- En-tête : titre de page et sous-titre à gauche, boutons ronds à droite (pause, réglages,
  avatar).
- Cartes blanches arrondies, sans bordure marquée, avec une ombre très discrète. Tuiles
  d'icônes pastel, pastilles de tags teintées, boutons pilules doux ou tonals.
- Interrupteurs à piste bleue ; champ actif entouré d'un contour bleu ; liste déroulante
  blanche dont la ligne sélectionnée est bleu pâle.
- Hiérarchie visible : titre de page 28, titre d'état 20, titre de carte 16, corps 14,
  secondaire 13, méta 12.

### Écrans sombres (référence du thème sombre)

- Même structure que les écrans clairs : barre latérale, cartes, tuiles, pastilles et
  contrôles gardent les mêmes tailles et les mêmes positions.
- Surfaces neutres presque noires : fond `#171b22`, carte `#202630`, bordure fine `#394352`,
  fond doux `#2a3340`, champ `#141921`. Texte blanc cassé `#edf1f7`, texte atténué `#a1adbd`.
- Cartes légèrement plus claires que le fond, ombre plus profonde, bordures fines. Un seul
  accent vif pour l'action principale, les interrupteurs et les tuiles.
- L'accent ambre, les halos lumineux et les dégradés des captures sombres appartiennent à
  l'application de référence. Ne pas les reprendre : l'application utilise `ACCENT_DARK`
  (`#8ab4f8` par défaut) ou l'accent choisi dans les 10 valeurs.
- Le menu de la zone de notification de la capture est un menu natif Windows. Ne pas le
  redessiner.

### Ce qui n'est pas repris

- Les textes, les noms de dossiers ou de cours, les dates, les compteurs et les données des
  captures.
- Les fonctionnalités propres aux applications de référence.
- Les logos, les icônes de marque et l'accent ambre de l'application sombre.
- Les sur-titres en capitales espacées et les badges numérotés décoratifs de la capture
  sombre.
- Le décor marketing autour des fenêtres (fond dégradé, grands titres publicitaires) : il ne
  fait pas partie de l'application.

## Fenêtre et plateforme Windows

- **Fenêtre** : titre « Syncthing Tray », taille intérieure par défaut 1040 × 720 px
  logiques, minimum 760 × 520 px logiques, redimensionnable. Barre de titre Windows standard
  avec réduire, agrandir et fermer. Les Snap Layouts de Windows 11 et Alt+F4 viennent de la
  barre de titre native. Aucune zone de glissement ni barre de titre personnalisée.
  Source : `st-desktop/src/main.rs`.
- **Mise à l'échelle (DPI)** : l'application raisonne en pixels logiques. egui/eframe applique
  le facteur Windows. Tester 100 %, 125 %, 150 % et 200 %, ainsi que le déplacement entre
  deux écrans de densités différentes. Aucune animation de disposition pendant le
  redimensionnement.
- **Taille minimale et bureau logique** : le bureau logique doit offrir au moins
  760 × 520 px. Exemples : 1920 × 1080 à 150 % donne 1280 × 720 px logiques (compatible) ;
  2560 × 1440 à 200 % donne 1280 × 720 px logiques (compatible) ; 1366 × 768 à 150 % donne
  911 × 512 px logiques (hauteur insuffisante, Windows peut rogner la fenêtre).
- **Thème** : `ThemeMode::Light`, `Dark` ou `System`. En mode `System`, l'application suit le
  mode clair/sombre de Windows. L'accent est un choix interne à l'application et ne modifie
  pas le thème Windows.
- **Police** : Segoe UI sous Windows, voir « Polices ».
- **Clavier** : Tab et Maj+Tab déplacent le focus, Entrée et Espace activent le contrôle
  focalisé, Échap annule ou ferme une modale et une confirmation, Ctrl+C copie le texte
  sélectionné. Les champs de saisie egui gardent les raccourcis Windows standard (Ctrl+C,
  Ctrl+V, Ctrl+X, Ctrl+A, Ctrl+Z). Alt+F4 ferme la fenêtre. Aucun raccourci global
  personnalisé n'existe aujourd'hui.
- **Boîtes de dialogue** : le choix du binaire Syncthing utilise la boîte de dialogue native
  Windows (`rfd::AsyncFileDialog`). Ne pas recréer d'explorateur de fichiers. Les dossiers et
  les URL s'ouvrent avec l'application par défaut de Windows.
- **Menu de la zone de notification** : s'il existe, c'est un menu natif Windows, clair ou
  sombre selon Windows. Ne pas dessiner de menu personnalisé.
- **Animations système** : Windows (DWM) gère les animations de réduire, agrandir, fermer et
  ancrer. L'application n'en ajoute aucune. Elle doit respecter le réglage Windows « Effets
  d'animation » (cible, voir « Mouvement »).
- **Souris et tactile** : cible principale souris et clavier. Boutons : 32 px minimum de haut
  (pilule 34 px, bouton rond 36 px). Exception documentée : l'interrupteur mesure 42 × 24 px.
  Pour un usage tactile, viser une zone de 40 × 40 px (non prioritaire aujourd'hui).
- **Accessibilité** : contraste, focus visible, clavier et texte non porteur de sens seul
  sont obligatoires. Narrateur (UI Automation), contraste élevé Windows et taille de texte
  Windows sont des cibles à traiter (voir « Écarts »).

## Polices

- **Proportionnelle** (`FontFamily::Proportional`) : `C:\Windows\Fonts\segoeui.ttf`
  (Segoe UI) est chargée en premier si le fichier existe. Sinon, repli sur DejaVu Sans ou
  Noto Sans sous Linux, puis sur la police intégrée d'egui. Windows 11 fournit aussi Segoe UI
  Variable ; l'application charge la police statique `segoeui.ttf`.
- **Monospace** (`FontFamily::Monospace`) : police monospace intégrée d'egui. Utilisée pour
  les identifiants d'appareil et de dossier, les noms de logger et les horodatages.
- **Choix Windows** : Segoe UI est le choix natif de Windows, pas une police de repli. Elle
  reste lisible à 12–14 px et s'accorde avec les réglages et les menus système. La hiérarchie
  vient de la taille, de l'espace et de la graisse (Semi-gras cible), pas d'une police
  décorative.
- **Graisse** : une seule graisse, Regular (400), est chargée. `RichText::strong()` ne charge
  pas de graisse grasse distincte. Cible Windows : charger Segoe UI Semi-gras (600) pour les
  titres et `strong()`. Aucune italique.
- **Couverture** : français, accents, chiffres, symboles usuels et chemins Windows. Pas de
  locale RTL prévue. Aucune police n'est embarquée dans le dépôt.
- **Rendu** : Windows gère le lissage du texte. Utiliser des tailles entières (voir « Échelle
  typographique ») pour rester net à 125 % et 150 %.
- Source : `st-desktop/src/main.rs` (`install_system_font`), `st-ui/src/theme.rs` (`apply`).

## Échelle typographique

Six tailles de texte et une taille monospace. C'est un ensemble fermé : aucune autre taille
n'est admise.

| Rôle | Taille | Graisse | Interligne | Usage |
| --- | --- | --- | --- | --- |
| `title` | 28 | Regular, Semi-gras cible | métrique Segoe UI (≈ 1,33 ×) | Titre de page, titre de l'assistant, écran « Prêt » |
| `heading` | 20 | Regular, Semi-gras cible | métrique Segoe UI | Titre d'état ou de résultat, nom d'application (À propos) |
| `card` | 16 | Regular, Semi-gras cible | métrique Segoe UI | Titres de cartes et de modales, noms de dossier et d'appareil |
| `body` | 14 | Regular | métrique Segoe UI | Corps, libellés, boutons, navigation, valeurs, réglages |
| `secondary` | 13 | Regular | métrique Segoe UI | Descriptions, aides, notices, journal, liens |
| `caption` | 12 | Regular | métrique Segoe UI | Méta, sous-titres, chemins, horodatages, tags, badges, version |
| `mono` | 12 | Regular (monospace) | métrique monospace | Identifiants d'appareil et de dossier, noms de logger, horodatages |

- **Interligne** : métrique par défaut de la police (Segoe UI ≈ 1,33 × la taille). Aucune
  hauteur de ligne personnalisée.
- **Interlettrage** : 0. Pas de capitales espacées ni de libellés en petites capitales.
- **Styles egui** (`theme.rs`, `apply`) : `Heading` 28, `Body` 14, `Button` 14, `Small` 12,
  `Monospace` 12.
- **Règles** : taille minimale 12 px. Pas de taille fractionnaire (11,5 ; 12,5 ; 13,5 ; 14,5 ;
  15,5). `strong()` et les titres visent Semi-gras ; en attendant, ne pas compter sur une
  graisse différente pour porter la hiérarchie.
- **Migration** : les anciennes tailles 11 ; 11,5 ; 12,5 ; 13,5 ; 14,5 ; 15 ; 15,5 ;
  17 ; 22 et 26 ont été ramenées aux rôles ci-dessus.

## Couleurs

### Rôles principaux (thème clair et sombre)

Tokens dans `st-ui/src/theme.rs` (`LIGHT_*`, `DARK_*`, `ACCENT`, `ACCENT_DARK`) et `apply()`.

| Rôle | Clair | Sombre | Token / usage |
| --- | --- | --- | --- |
| Fond de page, barre latérale | `#f3f5f8` | `#171b22` | `LIGHT_BACKGROUND`, `DARK_BACKGROUND`, `panel_fill` |
| Surface (carte, modale) | `#ffffff` | `#202630` | `LIGHT_SURFACE`, `DARK_SURFACE`, `window_fill` |
| Bordure (1 px) | `#dce2eb` | `#394352` | `LIGHT_BORDER`, `DARK_BORDER`, `window_stroke` |
| Texte principal | `#202b3c` | `#edf1f7` | `override_text_color` |
| Texte atténué | `#5d697b` | `#a1adbd` | `LIGHT_MUTED`, `DARK_MUTED`, `weak_text_color`, `muted_text()` |
| Fond doux (boutons doux, pistes, champs, onglets) | `#edf2f8` | `#2a3340` | `soft_fill`, `widgets.inactive.weak_bg_fill` |
| Fond de champ | `#ffffff` | `#141921` | `extreme_bg_color`, `text_edit_bg_color` |
| Fond discret (pastille de temps, sélecteur de thème) | `#f3f5f8` | `#262e3b` | `faint_bg_color`, `subtle_fill` |
| Accent par défaut | `#2864c5` | `#8ab4f8` | `ACCENT`, `ACCENT_DARK` |
| Focus clavier | accent | accent | `focus_ring` : anneau de 2 px, 2 px hors du contrôle, sans animation |
| Sélection de texte | accent × 0,22 + contour 1 px accent | idem | `visuals.selection` |
| Succès | `#1fa971` | `#1fa971` | `SECONDARY` (icônes, fonds, barres) |
| Erreur | `#e5484d` | `#e5484d` | `ERROR` (icônes, fonds, barres) |
| Avertissement | `#e09422` | `#e09422` | `WARNING` (icônes, fonds, barres) |
| Violet (tuiles, type Envoyer seulement) | `#7c5cfc` | `#7c5cfc` | `VIOLET` |
| Rose (tuiles, type Recevoir chiffré) | `#e2557a` | `#e2557a` | `ROSE` |
| Neutre (tags Inconnu / Déconnecté, journal DEBUG/INFO) | `Color32::GRAY` | `Color32::GRAY` | `dashboard.rs` |

### Thème sombre

- Le thème sombre réutilise exactement les mêmes rôles, tailles et espacements que le thème
  clair. Seuls les tokens de couleur changent (tableau ci-dessus).
- Fond presque noir, cartes plus claires, bordure fine, texte blanc cassé et texte atténué
  gris. Ombres de carte plus profondes pour détacher les surfaces.
- Le fond sombre garde la teinte bleu-gris du thème clair (`#171b22`, `#202630`) : ce n'est
  pas un noir générique. La hiérarchie vient du contraste fond/carte, de la bordure et de
  l'ombre, avec un seul accent.
- Un seul accent vif : `ACCENT_DARK` par défaut, ou l'accent choisi. Les icônes et tuiles
  pastel utilisent la palette `Tone` sombre.

### Accent, état et couleurs dérivées

- **Accents proposés** (`ACCENT_CHOICES`, 10 valeurs) : `#2864c5`, `#8ab4f8`, `#0ea5e9`,
  `#12b5a5`, `#16a34a`, `#65a30d`, `#eab308`, `#f97316`, `#dc2626`, `#db2777`. Une valeur
  vide ou invalide retombe sur l'accent par défaut du thème.
- **Texte sur aplat d'accent** (`on_accent`) : `#101828` si la luminance de l'accent dépasse
  0,62, sinon `#ffffff`. Toujours passer par `on_accent()` ; ne jamais forcer blanc sur un
  accent clair.
- **Texte d'accent sur fond teinté** (`accent_text`) : en sombre, mélange de l'accent avec
  blanc à 35 % ; en clair, si la luminance dépasse 0,58, mélange avec `#101828` à 45 % ;
  sinon l'accent.
- **Texte d'état** (`state_text`, utilisé par `tag_text` pour les badges et tags) : les
  couleurs vives `SECONDARY`, `ERROR`, `WARNING` et `GRAY` restent pour les fonds, barres et
  pastilles. Comme texte ou icône porteuse de sens, elles sont mélangées avec noir à 35 % en
  clair (`#146e49`, `#952f32`, `#926016`, `#535353`) ou avec blanc à 35 % en sombre
  (`#6dc7a3`, `#ee888b`, `#ebb96f`, `#acacac`).
- **Règle d'état** : un état ne se transmet jamais par la couleur seule. Ajouter une icône,
  un libellé ou un texte d'état.
- **Teintes d'accent** (multiplication gamma de l'accent) : sélection `0,22` ; survol d'un
  contrôle egui `0,12` ; actif `0,24` ; bordure survolée `0,45` ; tonal `0,12` clair /
  `0,24` sombre (survol `0,20` / `0,34`) ; fantôme survol `0,09` / `0,20` ; navigation
  sélectionnée `0,13` / `0,26` (survol `0,06` / `0,12`) ; tuile d'action pressée `0,20`,
  survolée `0,10`, anneau `0,35` ; tuile d'icône, badge, tag `0,13` / `0,24` ; notice
  `0,10` / `0,24` ; pastille d'état `0,15` ; rond d'en-tête `0,14` / `0,24` (survol du
  bouton rond `0,14`, pressé `0,24`, désactivé `0,55` du fond doux) ; segment de thème
  survolé `0,09` / `0,18`.
- **Palette des tuiles d'icônes** (`Tone` dans `dashboard.rs`), 5 tons en cycle :

| Ton | Fond clair | Icône claire | Fond sombre | Icône sombre |
| --- | --- | --- | --- | --- |
| Bleu | `#e3edfd` | `#1a56c4` | `#1d2b42` | `#9cc0ff` |
| Vert | `#e3f4e8` | `#137333` | `#1b3224` | `#7fd69a` |
| Ambre | `#feefe0` | `#9a4a00` | `#3a2b1c` | `#ffb871` |
| Violet | `#f0eefa` | `#5b4bb7` | `#2a2640` | `#c2b8ff` |
| Rose | `#fdecf6` | `#a02a6e` | `#3a2232` | `#ff9fd3` |

- **Interrupteur éteint** : piste `#cbd5e1` (clair) / `#3a4558` (sombre) ; bouton `#ffffff`,
  ou `#e8ecf2` désactivé.
- **QR code** : fond blanc `#ffffff`, modules noirs `#000000`, dans les deux thèmes.
- **Contraste élevé Windows** : cible non gérée aujourd'hui. Les contrôles doivent rester
  lisibles si Windows remplace les couleurs système (voir « Écarts »).

### Contrastes mesurés

Rapports calculés sur les couleurs du code (WCAG 2.1).

| Paire | Rapport | Règle |
| --- | --- | --- |
| `#202b3c` sur `#f3f5f8` | 13,06:1 | OK |
| `#202b3c` sur `#ffffff` | 14,26:1 | OK |
| `#5d697b` sur `#ffffff` | 5,57:1 | OK |
| `#5d697b` sur `#f3f5f8` | 5,10:1 | OK |
| `#5d697b` sur `#edf2f8` | 4,95:1 | OK |
| `#edf1f7` sur `#202630` | 13,41:1 | OK |
| `#a1adbd` sur `#202630` | 6,68:1 | OK |
| `#a1adbd` sur `#2a3340` | 5,61:1 | OK |
| `#2864c5` sur `#f3f5f8` | 5,17:1 | OK |
| `#2864c5` sur `#ffffff` | 5,65:1 | OK |
| `#8ab4f8` sur `#171b22` | 8,19:1 | OK |
| `#ffffff` sur `#2864c5` | 5,65:1 | OK (`on_accent`) |
| `#101828` sur `#eab308` | 9,25:1 | OK (`on_accent`) |
| `#146e49` sur `#ffffff` | 6,26:1 | OK (texte d'état succès, clair) |
| `#952f32` sur `#ffffff` | 7,69:1 | OK (texte d'état erreur, clair) |
| `#926016` sur `#ffffff` | 5,38:1 | OK (texte d'état avertissement, clair) |
| `#6dc7a3` sur `#202630` | 7,49:1 | OK (texte d'état succès, sombre) |
| `#ee888b` sur `#202630` | 6,18:1 | OK (texte d'état erreur, sombre) |
| `#ebb96f` sur `#202630` | 8,47:1 | OK (texte d'état avertissement, sombre) |
| `#acacac` sur `#202630` | 6,70:1 | OK (texte d'état neutre, sombre) |
| `#1fa971` sur `#ffffff` | 3,01:1 | OK de justesse pour une icône ; préférer `state_text` pour le texte |
| `#e5484d` sur `#ffffff` | 3,91:1 | Couleur vive : fonds, barres, pastilles |
| `#e09422` sur `#ffffff` | 2,49:1 | **Sous 3:1** : ne pas utiliser comme icône ou graphique porteur de sens |
| `#dce2eb` sur `#ffffff` | 1,30:1 | **Sous 3:1** : bordure décorative ; ne pas compter sur elle seule pour délimiter un champ |

Règles de contraste :

- Texte normal : au moins 4,5:1 sur son fond réel. Texte large (28 px) : au moins 3:1.
- Icône, focus, état ou limite de contrôle porteuse de sens : au moins 3:1.
- Les textes atténué et d'état sur les surfaces, le fond doux et les badges teintés sont
  vérifiés par le test `muted_and_state_texts_keep_readable_contrast` (`theme.rs`).

## Espacements

Échelle fermée : **0, 2, 4, 8, 12, 16, 20, 24, 28**. La valeur 2 sert uniquement aux
micro-espaces internes (remplissage vertical d'un badge, écart entre segments). Toutes les
autres valeurs sont sur une grille de 4 px, pour rester nettes à 125 % et 150 % sous Windows.

| Valeur | Rôle | Exemples |
| --- | --- | --- |
| 2 | Micro-espace interne | Écart entre segments du sélecteur de thème, remplissage vertical d'un tag |
| 4 | À l'intérieur d'un contrôle | Écart icône/texte, écart libellé/description, lignes de la grille de cases |
| 8 | Entre éléments d'un groupe | Écart de base egui, tuiles d'action, pastilles d'onglets, boutons ronds de l'en-tête |
| 12 | Entre cartes ou autour d'un séparateur | `CARD_GAP`, `row_divider` 12 + trait 1 px + 12, onglets → contenu |
| 16 | Entre groupes ou colonnes | Écart entre colonnes de l'aperçu, en-tête → contenu, bas de barre latérale |
| 20 | Remplissage d'un conteneur ou entre sections | Marge de carte et de modale, `SECTION_GAP`, colonnes de la grille de réglages, haut de barre latérale |
| 24 | Marge haute de la zone de contenu | Haut de la zone centrale |
| 28 | Marge latérale de la zone de contenu | Gauche et droite de la zone centrale |

Règles :

- **Échelle de proximité** : à l'intérieur d'un contrôle (4) < entre éléments (8–12) < entre
  groupes (20) ≤ remplissage du conteneur (20). Ne pas inverser ces niveaux.
- **Marges de page (cible)** : barre latérale gauche 20, droite 16, haut 20, bas 16 ; zone de
  contenu gauche/droite 28, haut 24, bas 20.
- **Marge intérieure d'une carte et d'une modale** : 20 sur les quatre côtés.
- **Séparateurs de lignes** : 12 px avant et après le trait de 1 px (`row_divider`,
  `setting_divider`).
- **Grille de réglages** : colonnes espacées de 20, lignes de 4.
- **Valeurs de disposition** (constantes, pas des espacements) : largeur de la barre latérale
  216 ; colonne de libellé des formulaires modaux 200 (`FORM_LABEL_WIDTH`) ; bas de page des
  réglages 140 ; seuil de suivi de section 72 ; largeur maximale du contenu 1200 (cible).
- **Exceptions admises** : 0, trait de 1 px, pourcentages, moitiés de taille et valeurs
  dérivées d'un composant (rayon, icône, colonne). Aucune autre valeur libre.

## Alignement

- **Grille des réglages** : libellé à gauche (largeur = largeur totale − colonne contrôle −
  20, minimum 120), contrôle à droite. Largeur du contrôle : 44 % de la carte, bornée
  170–330. Le sélecteur de thème utilise 286 ou `min(total − 160, 170)`.
- **Ligne de réglage** : titre 14 et description 12 atténuée empilés avec 4 px d'intervalle.
  Les interrupteurs et boutons sont alignés sur le bord droit.
- **Formulaires modaux** : libellé dans une colonne fixe de 200 px, aligné en haut
  (`horizontal_top`), contrôle dans la colonne restante ; 8 px sous chaque ligne.
- **Lignes de liste** : interrupteur (42 px) ou tuile d'icône, puis 4 px, puis colonne de
  texte ; bouton « Modifier » à droite sur la ligne du titre. Les tuiles sont toujours à
  gauche. Le texte long est tronqué avec `Label::truncate()`.
- **En-tête** : titre et sous-titre à gauche (4 px d'écart), contrôles ronds à droite
  (`right_to_left`, `Align::Center`, 8 px d'écart), bouton d'action de page à gauche des
  contrôles ronds.
- **Contenu dans un bouton pilule** : centré par le centre de la galley. Tuile d'action :
  icône centrée à 24 px du haut, libellé centré à 14 px du bas. Pastille d'état : icône à
  50 % du diamètre du rond.
- **Barre latérale** : icône de navigation à `gauche + 22`, libellé à `gauche + 42` ; bouton
  d'action latéral : icône à `gauche + 24`, libellé à `gauche + 42`. Icônes centrées
  verticalement.
- **Aperçu** : deux colonnes si la largeur disponible est ≥ 660 px (fenêtre d'environ 932 px
  avec la barre latérale de 216 px et les marges). Colonne droite : 31 % de la largeur,
  bornée 220–272. Colonne gauche : reste − 16, minimum 320. Écart : 16.
- **Défilement** : la page défile verticalement en entier. En réglages, les pastilles de
  raccourcis restent au-dessus de la zone de défilement.
- **Texte** : aligné à gauche, jamais justifié. Les textes longs et les chemins Windows
  (`C:\Users\...`) ne doivent ni chevaucher un contrôle ni sortir de leur carte, de 100 % à
  200 % de mise à l'échelle.

## Arrondis

Cinq rayons seulement, plus les formes dérivées. Ensemble fermé.

| Valeur | Rôle | Source |
| --- | --- | --- |
| 18 (`CARD_RADIUS`) | Cartes, modales | `theme.rs`, `dashboard.rs` |
| 14 | Menu (`menu_corner_radius`), bouton d'action latéral, tuiles d'action, anneau de pastille d'accent | `theme.rs`, `app.rs`, `dashboard.rs` |
| 12 (`NAV_RADIUS`) | Navigation, piste d'interrupteur, barre du sélecteur de thème | `theme.rs`, `app.rs` |
| 10 (`BUTTON_RADIUS`) | Boutons pilules, boutons egui natifs, champs, notices, recherche | `theme.rs`, `app.rs`, `dashboard.rs` |
| 8 | Tags, badges, pastilles de temps, échantillon de couleur, cadre du QR code | `dashboard.rs`, `app.rs` |
| 9 | Segment du sélecteur de thème : rayon de la barre (12) − marge (3) | `app.rs` |
| 3 | Barre de progression : hauteur (6) ÷ 2 | `dashboard.rs` |
| 30 % de la taille | Tuile d'icône, borné 8–14 ; logo (`brand`) | `icons.rs` |

- **Imbrication** : rayon intérieur = rayon extérieur − remplissage. Exemple : segment 9 dans
  une barre 12 avec 3 px de marge. L'anneau de focus reprend le rayon du contrôle et s'étend
  de 2 px vers l'extérieur.
- **Coins de la fenêtre native** : gérés par Windows (Windows 11 arrondit la fenêtre). Ne pas
  redessiner la barre de titre ni les coins de la fenêtre. Le rayon 18 s'applique aux cartes
  et aux modales dessinées par egui (`window_corner_radius`).
- **Icônes internes** : les arrondis des tracés sont calculés dans la boîte 24 × 24
  (`1,8 × k`, `2,2 × k`, etc.), pas des tokens d'interface.
- Les valeurs 3 et 9 sont les formes dérivées autorisées ; 6, 7 et 13 ont été ramenées
  aux rôles ci-dessus.

## Bordures et profondeur

- **Bordure** : 1 px, couleur `border` (`#dce2eb` clair, `#394352` sombre).
- **Séparateurs** : trait egui de 1 px.
- **Focus** : anneau de 2 px dans la couleur d'accent, 2 px hors du contrôle, forme du
  contrôle (rectangle arrondi ou cercle). Sans animation.
- **Élévation 0 (plat)** : fond de page, barre latérale, champs.
- **Élévation 1 (carte)** : `card_shadow`. Clair : décalage `[0, 2]`, flou 10, alpha noir 14.
  Sombre : décalage `[0, 6]`, flou 22, alpha noir 190.
- **Élévation 2 (menu, popup)** : `popup_shadow`. Décalage `[0, 8]`, flou 24, alpha noir 16
  (clair) / 190 (sombre).
- **Élévation 3 (fenêtre egui, modale)** : `window_shadow`. Décalage `[0, 10]`, flou 30,
  alpha noir 34 (clair) / 140 (sombre).
- **Bouton d'action latéral** : deux rectangles translatés de 4 px et 2 px, alpha noir 16
  (clair) / 130 (sombre), plus une bordure de 1 px.
- **Interrupteur** : petite ombre sous le bouton, alpha noir 24, décalage `[0, 1]`.
- **Fond des modales** : noir alpha 160.
- **Règles** : pas d'ombre sur les boutons, les champs ou les tuiles, sauf le bouton d'action
  latéral. Pas de soulèvement d'une carte au survol. La fenêtre native garde l'ombre de
  Windows (DWM) ; ne pas en dessiner une seconde.
- La bordure claire `#dce2eb` sur blanc ne mesure que 1,30:1. Les cartes se distinguent par le
  fond, l'espacement et l'ombre, pas par la bordure seule. Un champ interactif doit rester
  identifiable (cible : contour ≥ 3:1 ou fond distinct).

## Icônes

- **Un seul jeu**, dessiné au `Painter` : aucune image, aucune police d'icônes, aucun emoji.
  Boîte de référence 24 × 24, mise à l'échelle `k = côté / 24`. Épaisseur de trait
  `1,85 × k`, minimum 1,25 px. `Pause` et `Play` sont des formes pleines ; les autres sont
  des traits.
- **Icônes disponibles** (`icons::Icon`) : Home, Folder, Devices, Journal, Settings, Pause,
  Play, Refresh, Globe, Download, File, Check, Alert, Sparkle, Close, ChevronRight, Pencil,
  Plus, Search, Monitor, Sun, Moon, Info, Heart, Qr.
- **Tailles fermées** : 16 (icône en ligne, sélecteur de thème, loupe, notice), 18 (bouton
  rond, navigation, bouton latéral, croix d'effacement), 20 (tuile d'action). Tailles
  relatives : 50 % du rond pour une pastille d'état, 52 % de la tuile pour une tuile d'icône,
  64 % du logo pour `brand`.
- **Tuiles d'icônes** : 36 (listes, actions rapides, erreurs, téléchargements), 44 (état
  vide), 56 (logo et À propos).
- **Alignement** : icône centrée dans sa boîte carrée ; le trait est optiquement centré.
  L'icône accompagne toujours un texte, sauf dans un bouton rond ou une tuile d'action, qui
  porte alors une info-bulle et un nom accessible (cible).
- **Rendu Windows** : les tracés vectoriels restent nets à 100 %, 125 %, 150 % et 200 %.
  Ne pas importer d'icônes bitmap ni mélanger deux jeux.

## Composants

| Composant | Hauteur | Largeur / marge | Arrondi | Typo | Règles et états |
| --- | --- | --- | --- | --- | --- |
| Bouton pilule (`pill_button`) | 34 | Texte + 24 (12 de chaque côté) ou `min_width` | 10 | 14 | Variantes Primary, Tonal, Soft, Ghost, Danger. Focus 2 px. Désactivé : texte atténué. |
| Bouton egui natif | 32 | Remplissage 12 × 8 | 10 | 14 | Réservé aux menus contextuels, listes de choix et contrôles compacts. Pas aux actions de page. |
| Grand bouton d'accent (assistant) | 34 | Largeurs min 164, 170 | 10 | 14 | Doit utiliser la pilule Primary et `on_accent()`. Ne jamais forcer le texte blanc. |
| Bouton rond d'en-tête (`round_button`) | 36 × 36 | Icône 18 | cercle | — | Info-bulle obligatoire. Focus : cercle de rayon 20. |
| Avatar d'en-tête | 36 × 36 | Initiales | cercle | 12 | Centré. |
| Élément de navigation | 38 | Pleine largeur | 12 (`NAV_RADIUS`) | 14 | Icône 18, sélection teintée accent. |
| Bouton d'action latéral | 46 | Pleine largeur | 14 | 14 | Icône 18, ombre propre (voir Bordures). |
| Interrupteur (`toggle`) | 42 × 24 | Marge 3, bouton 18 | piste 12 | — | Animation 200 ms. Valeur mise à jour immédiatement. Focus 2 px. |
| Sélecteur de thème | 38 total (segments 32 + marge 3) | 3 segments, écart 2, icône 16 | barre 12, segment 9 | 12 | Segment sélectionné : accent + `on_accent()`. |
| Champ de texte | 32 minimum | Pleine largeur | 10 | 14 | Bordure 1 px, focus 2 px. |
| Champ de recherche | 32 minimum | Marge 12 × 8, icône 16, croix 18 | 10 | 14 | Effacement par croix ou Échap. |
| Ligne de liste | libre (minimum 40) | Marge 2 × 2 (aperçu dossier 2 × 4) | — | 16 (nom), 12 (détails) | Séparateur 12/12. Tuile ou interrupteur à gauche, action à droite. |
| Carte | libre | Marge 20, largeur disponible ≤ 1200 | 18 | — | Bordure 1 px, ombre niveau 1. |
| Tag / badge | libre | Marge 8 × 2 | 8 | 12 | `tag_text`. Jamais la couleur seule. |
| Pastille de temps | libre | Marge 8 × 4 | 8 | 12 monospace | Fond discret. |
| Barre de progression | 6 | Pleine largeur, remplissage min 6 | 3 | — | Couleur accent ou état. |
| Tuile d'action | 92 × 66 | Icône 20 à 24 px du haut | 14 | 12 | Libellé centré à 14 px du bas. Survol et appui teintés accent. |
| Échantillon d'accent | 26 × 26 | Anneau 2 px (sélection / survol) | cercle | — | Échantillon courant : 22 × 22, arrondi 8. |
| Fenêtre modale (`editor_modal`) | max `écran − 64`, min 240 | Largeur `écran − 120`, bornée 360–820 ; marge 20 | 18 | titre 16 | Fond noir alpha 160. Contenu défilant. Échap annule ou ferme. |
| QR code | 260 × 260 | Zone calme 2 modules | 8 | — | Fond blanc, modules noirs. |

- **Boutons de modale** : pilules de 34 px ; largeurs minimales 120 (« Enregistrer »),
  170 (« Créer et enregistrer »), 200 (« Copier l'identifiant »).
- **Focus clavier** : tous les contrôles peints (pilules, interrupteur, navigation, tuiles
  d'action, boutons ronds, avatar, bouton latéral, sélecteur de thème, pastilles d'accent)
  affichent l'anneau de 2 px. Tab parcourt les contrôles ; Entrée et Espace activent.
- **État désactivé** : même géométrie, texte atténué, fond atténué, curseur normal. Ne pas
  retirer le contrôle de l'ordre de tabulation s'il porte une information utile.

## Mise en page

- **Fenêtre** : 1040 × 720 par défaut, minimum 760 × 520 (`st-desktop/src/main.rs`).
  Redimensionnable, barre de titre native, aucune décoration personnalisée.
- **Barre latérale** : 216 px fixes, non redimensionnable, fond de page. Marges cibles :
  gauche 20, droite 16, haut 20, bas 16.
- **Zone centrale** : marges cibles gauche/droite 28, haut 24, bas 20. En-tête, puis 16 px,
  puis contenu défilant. En réglages : pastilles de raccourcis (34 px), puis 12 px, puis
  contenu.
- **Largeur maximale (cible)** : le contenu est centré et borné à 1200 px. Au-delà, les
  marges latérales grandissent au lieu d'étirer les cartes.
- **Cartes** : toujours la largeur disponible de la page, dans la limite de 1200 px.
- **Composition** : un titre de page, un sous-titre court, puis des cartes qui regroupent le
  contenu réel. Les cartes de même rôle (aperçu, métriques, listes) peuvent former une
  grille régulière. Pas de carte pour un simple espacement.
- **Aperçu** : deux colonnes à partir de 660 px de largeur disponible (fenêtre d'environ
  932 px). En dessous, les colonnes s'empilent.
- **Pages Dossiers / Appareils** : texte d'introduction 13, 14 px, champ de recherche, 12 px,
  puis une seule carte listant les lignes.
- **Modales** : largeur `écran − 120`, bornée 360–820 ; hauteur maximale `écran − 64`,
  minimum 240 ; contenu défilant si nécessaire. Échap annule ou ferme ; dans une
  confirmation de suppression, Échap annule d'abord la confirmation.
- **Pas de points de rupture supplémentaires.** Aucun défilement horizontal à la taille
  minimale. Aucune animation de disposition pendant le redimensionnement.

## Mouvement

Principe : aucun moment mort, aucun mouvement inutile. La réponse à l'utilisateur est
immédiate. L'application ne duplique aucune animation de fenêtre Windows.

| Rôle | Durée | Courbe | Usage |
| --- | --- | --- | --- |
| `feedback` | 0 ms (image suivante) | aucune | Survol, appui, focus : changement de couleur immédiat, curseur main. Pas d'échelle ni de rebond. |
| `toggle` | 200 ms | `cubic_out` (`animate_bool_responsive` d'egui) | Déplacement du bouton d'interrupteur uniquement. La valeur change immédiatement. |
| `overlay-enter` (cible) | 160 ms | `cubic-bezier(0.2, 0, 0, 1)` | Future modale ou menu : opacité et échelle 0,98 → 1 depuis le déclencheur. Aucune transition aujourd'hui. |
| `overlay-exit` (cible) | 110 ms | `cubic-bezier(0.3, 0, 1, 1)` | Sortie plus courte que l'entrée (environ un tiers). Aucune transition aujourd'hui. |
| `spinner` | continu | linéaire | `egui::Spinner` seulement pendant une opération réelle (connexion, journal, enregistrement, test). S'arrête à la fin. |
| `reduced-motion` | 0 ms | aucune | Effets d'animation Windows désactivés : interrupteur instantané, aucune translation, échelle ou fondu. Les couleurs, le focus et le spinner restent. |

- **Appui** : le fond s'assombrit (accent) ou s'éclaircit (sombre) dès que le bouton est
  enfoncé, sans attendre le relâchement. Le relâchement déclenche l'action. Le même retour
  s'applique à Entrée et Espace. Pas d'effet ressort : convention d'un outil de bureau
  Windows.
- **Survol** : changement de teinte ou de bordure immédiat. Pas de soulèvement de carte, pas
  d'ombre portée, pas d'agrandissement.
- **Focus** : anneau de 2 px immédiat, sans expansion depuis zéro.
- **Modales, menus, changement de page** : sans transition aujourd'hui. Si une transition est
  ajoutée plus tard, utiliser `overlay-enter` et `overlay-exit`, jamais depuis une échelle 0
  ni un déplacement latéral.
- **Chargement** : un spinner seulement quand une opération réelle est en cours. Pas de
  délai artificiel, pas de spinner clignotant.
- **Mouvement réduit** : lire le réglage Windows « Effets d'animation » (cible, pas encore
  fait). Ne jamais supprimer le retour de couleur, le focus ou l'état.
- **Fenêtre** : réduire, agrandir, fermer, ancrer et changer de bureau virtuel sont gérés
  par Windows. Aucune animation de disposition pendant le redimensionnement.

## Voix et textes

- **Langue** : français. Tutoiement (« tu », « ton dossier »).
- **Actions** : infinitif ou impératif court (« Tout analyser », « Voir tout », « Modifier »,
  « Réessayer », « Enregistrer », « Annuler », « Fermer »). Une action qui ouvre une boîte de
  dialogue se termine par « … » (« Choisir… »).
- **Ponctuation** : guillemets français « », points de suspension …, virgule décimale.
- **Nombres et dates** : tailles et débits via `format_rate` / `format_size` ; pourcentages
  arrondis à l'entier ; heures locales `HH:MM:SS`.
- **Chemins Windows** : backslash et lettre de lecteur (`C:\Users\...`). Les identifiants
  d'appareil et de dossier restent en monospace.
- **Raccourcis** : écrire « Ctrl+C », « Échap », « Tab », « Entrée », « Espace ».
- **Aide** : un texte d'aide explique une conséquence ou une contrainte (« les fichiers sur
  le disque ne sont pas supprimés »). Ne pas répéter le libellé ou le titre. Pas de texte
  décoratif ni de nom factice.
- **Erreurs** : donner la cause et l'étape suivante. Conserver les données saisies.

## Interdits et choix intentionnels

- **Interdits** :
  - images, polices d'icônes ou emoji comme icônes ;
  - barre de titre personnalisée, coins de fenêtre redessinés ou animation de fenêtre
    ajoutée par-dessus Windows ;
  - ombre ou soulèvement d'une carte au survol ; ombre sur les boutons et les champs ;
  - animation au repos, pulsation permanente, rebond ou ressort sur les contrôles ;
  - animation de disposition pendant le redimensionnement ;
  - état transmis par la couleur seule ;
  - texte blanc forcé sur un accent clair ;
  - texte plus petit que 12 px, taille de police fractionnaire, rayon ou espacement hors
    des ensembles fermés ;
  - libellés en capitales espacées ou tout en capitales (hors sigles), sur-titres
    décoratifs au-dessus des titres, numérotation décorative (hors étapes réelles de
    l'assistant) ;
  - mot d'un titre mis en couleur ou en gras pour décorer, flèche « → » ajoutée au texte
    d'un bouton ou d'un lien ;
  - dégradés décoratifs, verre, lueur, cartes imbriquées ;
  - couleur littérale hors des tokens listés (sauf `GRAY`, blanc, noir et alphas listés).
- **Choix intentionnels** :
  - les icônes sont peintes au `Painter` et suivent le thème et l'accent ;
  - Segoe UI et la teinte bleu-gris sont des choix Windows assumés, pas des valeurs par
    défaut ;
  - le monospace sert uniquement aux identifiants et aux horodatages réels, jamais de
    costume décoratif ;
  - les captures de référence servent de modèle visuel, sans copie de code, de textes, de
    fonctionnalités ni de marques ;
  - les textes sont sélectionnables et copiables avec Ctrl+C (`selectable_labels = true`) ;
  - le thème sombre reprend la structure des captures sombres avec l'accent de l'application,
    pas l'accent ambre ni les halos de l'application de référence ;
  - le mouvement est sobre : seul l'interrupteur se déplace, le reste répond par la couleur ;
  - les animations de fenêtre et les Snap Layouts viennent de Windows ;
  - les actions destructrices demandent une confirmation, pas une double confirmation.

## Correspondance dans le code

| Élément | Emplacement canonique |
| --- | --- |
| Couleurs, `LIGHT_MUTED`, `DARK_MUTED`, `state_text`, `tag_text`, `on_accent`, `accent_text` | `syncthingtray-rs/crates/st-ui/src/theme.rs` |
| `CARD_RADIUS`, `BUTTON_RADIUS`, `NAV_RADIUS`, `CARD_GAP`, `CONTENT_MAX_WIDTH`, `focus_ring`, `apply`, `card`, `card_shadow`, `pill_button`, `toggle` | `syncthingtray-rs/crates/st-ui/src/theme.rs` |
| Icônes peintes, `icon_tile`, `brand`, `round_button` | `syncthingtray-rs/crates/st-ui/src/icons.rs` |
| Fenêtre, taille, titre, police système, thème système, boîte de dialogue native, arrêt à la fermeture | `syncthingtray-rs/crates/st-desktop/src/main.rs` |
| Barre latérale, navigation, réglages, assistant, À propos, `SECTION_GAP`, `FORM_LABEL_WIDTH` | `syncthingtray-rs/crates/st-ui/src/app.rs` |
| En-tête, aperçu, listes, modales, tons, badges, barre de progression, `row_divider` | `syncthingtray-rs/crates/st-ui/src/dashboard.rs` |
| Mode de thème, accent, `stop_syncthing_on_exit` | `syncthingtray-rs/crates/st-core/src/settings.rs` |
| Tests de contraste et de focus clavier | `syncthingtray-rs/crates/st-ui/src/theme.rs` |
| Tests de mise en page | `syncthingtray-rs/crates/st-ui/src/app.rs`, `syncthingtray-rs/crates/st-ui/src/dashboard.rs` |

## Écarts

Les tokens `LIGHT_MUTED`, `DARK_MUTED`, `state_text`, `tag_text`, `focus_ring` et
`CARD_GAP` centralisé sont maintenant dans `theme.rs` sur `master`, avec les tests de
contraste et de focus clavier.

| # | Règle | Écart constaté | Source |
| --- | --- | --- | --- |
| 1 | Graisse | Seule Segoe UI Regular est chargée. `strong()` ne charge pas de graisse Semi-gras. | `st-desktop/src/main.rs`, `theme.rs` |
| 2 | Couleurs centralisées | `Tone`, les couleurs de l'interrupteur, `GRAY`, le blanc et le noir restent des littéraux locaux documentés. Plus de 15 facteurs `gamma_multiply` remplacent des tokens de teinte nommés. | `dashboard.rs`, `theme.rs` |
| 3 | Contraste des champs | La bordure de champ `#dce2eb` sur `#ffffff` mesure 1,30:1 : un champ blanc sur une carte blanche n'est pas identifiable par sa seule bordure. Le focus clavier des champs et le contour de recherche sont accent 2 px ; les icônes d'avertissement passent par `state_text` / `tag_text`. | `theme.rs`, `dashboard.rs` |
| 4 | Mouvement tokenisé | Aucune constante de durée ou de courbe : 0,2 s vient de la valeur par défaut d'egui. Le réglage Windows « Effets d'animation » n'est pas lu. Les modales et menus n'ont pas de transition (choix actuel), donc aucun token d'entrée ou de sortie n'est utilisé. | `theme.rs`, `dashboard.rs`, `app.rs` |
| 5 | Accessibilité Windows | Les contrôles peints n'exposent pas de nom accessible à UI Automation ou au Narrateur. Le mode contraste élevé et la taille de texte Windows ne sont pas lus. | `theme.rs`, `icons.rs`, `app.rs`, `dashboard.rs` |
| 6 | Vérification DPI et multi-écran | Aucun rendu réel n'a été contrôlé à 100 %, 125 %, 150 % ou 200 %, ni sur deux écrans de densités différentes, ni en contraste élevé. | vérification Windows à faire |

## Vérification sur Windows

À faire sur Windows 10 et Windows 11 après toute modification visuelle :

1. **Écrans** : 100 %, 125 %, 150 %, 200 % ; déplacer la fenêtre entre deux écrans de
   densités différentes ; agrandir, réduire, ancrer à gauche et à droite ; taille minimale
   760 × 520.
2. **Thèmes** : Clair, Sombre, Système ; changer le thème Windows pendant que l'application
   est ouverte ; vérifier la barre de titre native dans les deux thèmes.
3. **Clavier** : Tab et Maj+Tab (anneau visible sur chaque contrôle peint), Entrée et Espace
   (même action que le clic), Échap dans une modale et dans une confirmation, Ctrl+C sur un
   texte sélectionné, Alt+F4.
4. **Mouvement** : activer puis désactiver « Effets d'animation » dans Windows ; vérifier
   l'interrupteur, les spinners, l'absence de mouvement au repos.
5. **Textes** : libellés longs en français, chemins `C:\...`, identifiants de 56 caractères ;
   aucun texte tronqué à tort, aucun chevauchement à 100 % et à 150 %.
6. **Accessibilité** : ordre de tabulation logique, état jamais transmis par la couleur
   seule, Narrateur sur les contrôles peints (cible), contraste élevé Windows (cible).
7. **Rendu** : icônes nettes, ombres discrètes, cartes non étirées au-delà de 1200 px,
   aucune barre de titre personnalisée, aucune animation de fenêtre ajoutée.
