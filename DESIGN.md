# DESIGN.md — Syncthing Tray (Rust)

Système visuel de l'interface de bureau native (Windows, egui/eframe 0.38) du dossier
`syncthingtray-rs/`. Ce fichier décrit uniquement des valeurs déjà présentes dans le code
(`theme.rs`, `icons.rs`, `app.rs`, `dashboard.rs`, `st-desktop/src/main.rs`). Il ne définit
aucune nouvelle valeur. Les unités sont des pixels logiques egui (`f32`), la mise à l'échelle
de l'écran est faite par egui/eframe.

Aucun rendu réel n'a été inspecté pour rédiger ce fichier : les valeurs viennent du code, pas
d'une capture d'écran.

## Direction

- Concept : interface d'outil dense et calme, inspirée du style « Course Sync » — fond très
  clair bleu-gris, cartes blanches arrondies, accent bleu, tuiles d'icônes pastel, barre
  latérale de 216 px. Le thème sombre garde la même structure avec des surfaces neutres.
- Qualités visées : lisible, sobre, groupé par cartes, repérable au premier coup d'œil par
  la couleur d'état.
- Caractère du mouvement : quasi statique ; seul l'interrupteur anime son déplacement
  (voir Mouvement).
- Plateforme : application de bureau native Windows (eframe), fenêtre 1040 × 720 par défaut,
  minimum 760 × 520 ; le même code prévoit Linux et Android.

## Polices

- **Proportionnelle** (`FontFamily::Proportional`) : une police système est chargée en
  premier si elle existe, dans cet ordre : `C:\Windows\Fonts\segoeui.ttf` (Segoe UI, Windows),
  puis DejaVu Sans / Noto Sans sous Linux. Si aucun fichier n'est trouvé, egui garde sa police
  proportionnelle intégrée. Une seule graisse (Regular) est chargée ; `RichText::strong()`
  met en valeur sans charger de graisse grasse distincte.
- **Monospace** (`FontFamily::Monospace`) : police monospace intégrée d'egui (aucune police
  système n'y est ajoutée). Utilisée pour les identifiants d'appareil, les noms de logger,
  les horodatages et les identifiants de dossier.
- Aucun fichier de police n'est embarqué dans le dépôt. Le repli est la police d'egui.
- Source : `st-desktop/src/main.rs` (`install_system_font`), `st-ui/src/theme.rs` (`apply`).

## Échelle typographique

Tailles déclarées dans le style egui (`theme.rs`, `apply`) :

| Style egui | Taille | Rôle |
| --- | --- | --- |
| `TextStyle::Heading` | 26 | Titre de page, `ui.heading` (assistant) |
| `TextStyle::Body` | 14,5 | Corps de texte par défaut |
| `TextStyle::Button` | 14 | Libellé de bouton egui natif |
| `TextStyle::Small` | 12 | Petit texte |
| `TextStyle::Monospace` | 12,5 | Texte monospace par défaut |

Tailles réellement utilisées dans les écrans (via `RichText::size`, `FontId::proportional`
ou `FontId::monospace`) :

| Rôle observé | Taille | Exemples |
| --- | --- | --- |
| Titre d'écran exceptionnel | 28 | « Prêt » (fin de l'assistant) |
| Titre de page / en-tête | 26 | `header_ui`, `ui.heading`, titres de page |
| Nom d'application (À propos) | 22 | « Syncthing Tray » |
| Titre d'état / résultat | 20 | Carte d'état « À jour », carte hors ligne |
| Titre de carte (`card_title`) | 17 | « À propos du projet » (page À propos) |
| État vide | 17 | « Aucun dossier », « Aucun résultat », « Aucun appareil » |
| Titre de carte / en-tête de bloc / titre de modale | 16 | « Appareils », « Changements récents », « Actions rapides », « Erreurs (n) », « Téléchargements en cours », « Messages récents », titres des modales |
| Nom de dossier / appareil (listes) | 15,5 | `folder_list_row`, `device_list_row` |
| Nom d'application (barre latérale) | 16 | « Syncthing Tray » |
| Valeur de résumé (assistant) | 15 | `summary_row` |
| Nom d'élément (aperçu, À propos) | 14,5 ; 15 | Ligne dossier de l'aperçu ; « Logiciel libre » |
| Libellé, bouton, navigation | 14 | `setting_row`, `pill_button`, `nav_button`, `sidebar_action`, `left_label` |
| Texte d'information / lien / titre d'élément | 13,5 | Noms d'appareils (aperçu), fins de section, erreurs de journal |
| Texte courant secondaire | 13 | Descriptions, aides, notices, vides, lignes de journal |
| Méta / sous-titre | 12,5 | Sous-titres de cartes, adresse, avatar, sélecteur de thème, chemin |
| Petit texte | 12 | Lignes de détails, tailles, `TextStyle::Small` |
| Méta compacte | 11,5 | Détails d'appareils, noms de logger, horodatage, tuile d'action |
| Étiquette / badge / version | 11 | Tags, badges, pastille de temps, version en barre latérale |

## Couleurs

### Rôles principaux (thème clair et sombre)

Tokens dans `st-ui/src/theme.rs` (`LIGHT_*`, `DARK_*`, `ACCENT`, `ACCENT_DARK`) et
`apply()`.

| Rôle | Clair | Sombre | Token / usage |
| --- | --- | --- | --- |
| Fond de page, barre latérale | `#f3f5f8` | `#171b22` | `LIGHT_BACKGROUND`, `DARK_BACKGROUND`, `panel_fill` |
| Surface (carte, fenêtre) | `#ffffff` | `#202630` | `LIGHT_SURFACE`, `DARK_SURFACE`, `window_fill` |
| Bordure (1 px) | `#dce2eb` | `#394352` | `LIGHT_BORDER`, `DARK_BORDER`, `window_stroke` |
| Texte principal | `#202b3c` | `#edf1f7` | `override_text_color` |
| Texte atténué | `#667386` | `#a1adbd` | `weak_text_color` / `muted_text()` |
| Fond doux (boutons doux, pistes, champs, onglets) | `#edf2f8` | `#2a3340` | `soft_fill`, `widgets.inactive.weak_bg_fill` |
| Fond de champ | `#ffffff` | `#141921` | `extreme_bg_color`, `text_edit_bg_color` |
| Fond discret (pastille de temps, sélecteur de thème) | `#f3f5f8` | `#262e3b` | `faint_bg_color`, `subtle_fill` |
| Accent par défaut | `#2864c5` | `#8ab4f8` | `ACCENT`, `ACCENT_DARK` |
| Succès | `#1fa971` | `#1fa971` | `SECONDARY` |
| Erreur | `#e5484d` | `#e5484d` | `ERROR` |
| Avertissement | `#e09422` | `#e09422` | `WARNING` |
| Violet (tuiles, type Envoyer seulement) | `#7c5cfc` | `#7c5cfc` | `VIOLET` |
| Rose (tuiles, type Recevoir chiffré) | `#e2557a` | `#e2557a` | `ROSE` |
| Neutre (tags Inconnu / Déconnecté, journal DEBUG/INFO) | `Color32::GRAY` | `Color32::GRAY` | `dashboard.rs` |

### Accent et couleurs dérivées

- Accents proposés (`ACCENT_CHOICES`, 10 valeurs) : `#2864c5`, `#8ab4f8`, `#0ea5e9`,
  `#12b5a5`, `#16a34a`, `#65a30d`, `#eab308`, `#f97316`, `#dc2626`, `#db2777`. Une valeur
  vide ou invalide retombe sur l'accent par défaut du thème.
- Texte sur aplat d'accent (`on_accent`) : `#101828` si la luminance de l'accent dépasse
  0,62, sinon blanc.
- Texte d'accent sur fond teinté (`accent_text`) : en sombre, mélange de l'accent avec blanc
  à 35 % ; en clair, si luminance > 0,58, mélange avec `#101828` à 45 % ; sinon l'accent.
- Teintes d'accent (multiplication gamma de l'accent) : sélection `0,22` ; survol d'un
  contrôle egui `0,12` ; actif `0,24` ; bordure survolée `0,45` ; tonal `0,12` clair /
  `0,24` sombre (survol `0,20` / `0,34`) ; fantôme survol `0,09` / `0,20` ; navigation
  sélectionnée `0,13` / `0,26` (survol `0,06` / `0,12`) ; tuile d'action pressée `0,20`,
  survolée `0,10`, anneau `0,35` ; tuile d'icône, badge, tag `0,13` / `0,24` ; notice
  `0,10` / `0,24` ; pastille d'état `0,15` ; rond d'en-tête `0,14` / `0,24` (survol du
  bouton rond `0,14`, pressé `0,24`, désactivé `0,55` du fond doux) ; segment de thème
  survolé `0,09` / `0,18`.
- Palette des tuiles d'icônes (`Tone` dans `dashboard.rs`), 5 tons en cycle :

| Ton | Fond clair | Icône claire | Fond sombre | Icône sombre |
| --- | --- | --- | --- | --- |
| Bleu | `#e3edfd` | `#1a56c4` | `#1d2b42` | `#9cc0ff` |
| Vert | `#e3f4e8` | `#137333` | `#1b3224` | `#7fd69a` |
| Ambre | `#feefe0` | `#9a4a00` | `#3a2b1c` | `#ffb871` |
| Violet | `#f0eefa` | `#5b4bb7` | `#2a2640` | `#c2b8ff` |
| Rose | `#fdecf6` | `#a02a6e` | `#3a2232` | `#ff9fd3` |

- Interrupteur éteint : piste `#cbd5e1` (clair) / `#3a4558` (sombre) ; bouton blanc
  `#ffffff`, ou `#e8ecf2` désactivé.
- QR code : fond blanc `#ffffff`, modules noirs `#000000`, quelle que soit le thème.
- Sélection de texte : fond accent à 0,22, contour 1 px accent.

### Contrastes mesurés (calculés sur les couleurs du code)

| Paire | Rapport | Remarque |
| --- | --- | --- |
| `#202b3c` sur `#f3f5f8` | 13,06:1 | OK |
| `#202b3c` sur `#ffffff` | 14,26:1 | OK |
| `#667386` sur `#ffffff` | 4,81:1 | OK |
| `#667386` sur `#f3f5f8` | 4,41:1 | sous 4,5:1 |
| `#667386` sur `#edf2f8` | 4,28:1 | sous 4,5:1 |
| `#edf1f7` sur `#202630` | 13,41:1 | OK |
| `#a1adbd` sur `#202630` | 6,68:1 | OK |
| `#a1adbd` sur `#2a3340` | 5,61:1 | OK |
| `#2864c5` sur `#f3f5f8` | 5,17:1 | OK |
| `#8ab4f8` sur `#171b22` | 8,19:1 | OK |
| `#ffffff` sur `#2864c5` | 5,65:1 | OK |
| `#101828` sur `#eab308` | 9,25:1 | OK (`on_accent`) |
| `#1fa971` sur `#ffffff` | 3,01:1 | sous 4,5:1 |
| `#e5484d` sur `#ffffff` | 3,91:1 | sous 4,5:1 |
| `#e5484d` sur `#202630` | 3,88:1 | sous 4,5:1 |
| `#e09422` sur `#ffffff` | 2,49:1 | sous 4,5:1 |

Les contrastes des textes sur fonds teintés (badges, tags, notices) ne sont pas mesurés ici.

## Espacements

Valeurs présentes dans le code : 1, 2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 18, 20, 22, 28.

| Rôle | Valeur | Source |
| --- | --- | --- |
| Marge intérieure d'une carte | 20 (les 4 côtés) | `theme::card_response` |
| Marge de la barre latérale | gauche 18, droite 14, haut 20, bas 16 | `app.rs` |
| Marge de la zone de contenu | gauche/droite 28, haut 24, bas 18 | `app.rs` |
| Écart entre deux cartes | 12 (`CARD_GAP`) | `app.rs`, `dashboard.rs` |
| Écart entre deux sections de réglages | 20 (`SECTION_GAP`) | `app.rs` |
| Ligne de séparation entre lignes | 12 + `separator()` + 12 | `row_divider`, `setting_divider` |
| En-tête → contenu | 18 | `app.rs` |
| Barre d'onglets de réglages → contenu | 12 | `app.rs` |
| Écart de base egui (`item_spacing`) | 10 × 10 | `theme::apply` |
| Padding de bouton egui natif | 14 × 8 | `theme::apply` |
| Grille de réglages (libellé / contrôle) | colonnes espacées de 20, lignes de 4 | `setting_row_sized` |
| Colonne de libellé des formulaires modaux | 200 | `FORM_LABEL_WIDTH` |
| Grille de cases à cocher (modales) | 28 × 3 | `folder_editor_ui`, `device_editor_ui` |
| Écart entre tuiles d'action | 8 × 8 | `quick_actions_card` |
| Écart entre pastilles d'onglets de réglages | 8 × 8 | `settings_tabs_ui` |
| Écart entre pastilles de tags | 6 × 4 | `overview_folder_row`, `device_list_row` |
| Bas de page des réglages | 140 | `settings_page_ui` |
| Seuil de suivi de section (haut visible) | 72 | `settings_page_ui` |

## Alignement

- Grille des réglages : libellé à gauche (largeur = largeur totale − colonne contrôle − 20,
  minimum 120), contrôle à droite. Largeur du contrôle : 44 % de la carte, bornée 170–330 ;
  le sélecteur de thème utilise 286 ou `min(total − 160, 170)`.
- Chaque ligne de réglage empile titre (14) et description (12, atténuée) avec 3 px
  d'intervalle. Les contrôles de type interrupteur ou bouton sont alignés sur le bord droit.
- Formulaires modaux : libellé dans une colonne fixe de 200 px, aligné en haut
  (`horizontal_top`), contrôle dans la colonne restante ; 8 px sous chaque ligne.
- Lignes de liste : interrupteur (42 px) ou tuile d'icône, puis 4 px, puis colonne de texte ;
  bouton « Modifier » à droite sur la ligne du titre. Les tuiles d'icône sont toujours à
  gauche ; le texte est tronqué avec `Label::truncate()`.
- En-tête : titre et sous-titre à gauche (3 px d'écart), contrôles ronds à droite
  (`right_to_left`, `Align::Center`, 8 px d'écart), bouton d'action de page à gauche des
  contrôles ronds.
- Contenu centré dans un bouton pilule par le centre de la galley ; tuile d'action : icône
  centrée à 24 px du haut, libellé centré à 14 px du bas ; pastille d'état : icône à 50 % de
  la taille du rond.
- Barre latérale : icône de navigation à `left + 22`, libellé à `left + 42` ; bouton d'action
  latéral : icône à `left + 24`, libellé à `left + 42` ; icônes centrées verticalement.
- Colonnes de l'aperçu : deux colonnes si la largeur disponible ≥ 660 ; colonne droite 31 %
  de la largeur, bornée 220–272 ; colonne gauche = reste − 16, minimum 320 ; écart 16.
- La page défile verticalement en entier ; les pastilles de raccourcis des réglages restent
  au-dessus de la zone de défilement.

## Arrondis

| Valeur | Rôle | Source |
| --- | --- | --- |
| 18 (`CARD_RADIUS`) | Cartes, coins de fenêtre, fenêtres modales | `theme.rs`, `dashboard.rs` |
| 14 | Menu (`menu_corner_radius`), bouton d'action latéral, tuiles d'action, anneau de pastille d'accent | `theme.rs`, `app.rs`, `dashboard.rs` |
| 13 | Pastille d'accent sélectionnée (cercle) | `app.rs` |
| 12 (`NAV_RADIUS`) | Navigation, piste d'interrupteur, barre du sélecteur de thème, survol d'interrupteur (13) | `theme.rs`, `app.rs` |
| 10 (`BUTTON_RADIUS`) | Boutons pilules, boutons egui natifs, champs, notices, recherche | `theme.rs`, `app.rs`, `dashboard.rs` |
| 9 | Segment du sélecteur de thème | `app.rs` |
| 8 | Encadré de l'identifiant d'appareil | `dashboard.rs` |
| 7 | Tags et badges | `dashboard.rs` |
| 6 | Pastille de temps, échantillon de couleur, fond du QR code | `dashboard.rs`, `app.rs` |
| 3 | Barre de progression | `dashboard.rs` |
| 30 % de la taille | Tuile d'icône, borné 6–14 ; logo (`brand`) | `icons.rs` |

Icônes internes : les arrondis des tracés sont calculés dans la boîte 24 × 24
(`1,8 × k`, `2,2 × k`, etc.), pas des tokens d'interface.

## Bordures et profondeur

- Bordure : 1 px, couleur `border` du thème (`#dce2eb` clair, `#394352` sombre).
- Séparateurs : trait egui de 1 px.
- Ombres de carte (`card_shadow`) :
  - clair : décalage `[0, 2]`, flou 10, alpha noir 14 ;
  - sombre : décalage `[0, 6]`, flou 22, alpha noir 190.
- Fenêtres et menus (`apply`) : `window_shadow` décalage `[0, 10]`, flou 30, alpha noir 34
  (clair) / 140 (sombre) ; `popup_shadow` décalage `[0, 8]`, flou 24, alpha noir 16
  (clair) / 190 (sombre).
- Bouton d'action latéral : deux rectangles translatés de 4 px et 2 px, alpha noir 16
  (clair) / 130 (sombre), plus une bordure 1 px.
- Bouton d'interrupteur : petite ombre sous le bouton, alpha noir 24, décalage `[0, 1]`.
- Backdrop des modales : noir alpha 160.

## Icônes

- Un seul jeu, dessiné au `Painter` : aucune image ni police d'icônes. Boîte de référence
  24 × 24, mise à l'échelle `k = côté / 24`. Épaisseur de trait `1,85 × k`, minimum 1,25 px.
  `Pause` et `Play` sont des formes pleines ; les autres sont des traits.
- Icônes disponibles (`icons::Icon`) : Home, Folder, Devices, Journal, Settings, Pause, Play,
  Refresh, Globe, Download, File, Check, Alert, Sparkle, Close, ChevronRight, Pencil, Plus,
  Search, Monitor, Sun, Moon, Info, Heart.
- Tailles observées :
  - 15 : segment du sélecteur de thème ;
  - 16 : notice, loupe de recherche, icône seule ;
  - 18 : bouton rond (36 px), navigation (38 px), bouton latéral (46 px), croix d'effacement
    de la recherche ;
  - 20 : tuile d'action ;
  - 50 % du rond : pastille d'état (22 ou 40 px) ;
  - 52 % de la tuile : tuile d'icône (`icon_tile`) ;
  - 64 % du logo : logo (`brand`, tailles 32 et 56).
- Tailles de tuile d'icône utilisées : 36 (aperçu, actions rapides, dossiers, appareils y compris l'appareil courant, erreurs, téléchargements, modèles de page), 44 (état vide), 56 (logo À propos, `brand`).

## Composants

| Composant | Hauteur | Padding / largeur | Arrondi | Typo | Source |
| --- | --- | --- | --- | --- | --- |
| Bouton pilule (`pill_button`) | 34 | largeur = texte + 28, ou `min_width` | 10 | 14 | `theme.rs` |
| Variantes pilule | — | Primary, Tonal, Soft, Ghost, Danger | 10 | 14 | `theme.rs` |
| Bouton egui natif | `interact_size.y` 32 (+ padding 14 × 8) | — | 10 | 14 | `theme.rs` |
| Grand bouton d'accent natif (assistant) | 34 (min) | largeurs min : 164, 170 | 10 | 14 | `app.rs` |
| Boutons de modale (pilules) | 34 | largeurs min : 120 (« Enregistrer »), 170 (« Créer et enregistrer »), 200 (« Copier l'identifiant ») | 10 | 14 | `dashboard.rs` |
| Bouton rond d'en-tête (`round_button`) | 36 × 36 | icône 18 | cercle | — | `icons.rs` |
| Avatar d'en-tête | 36 × 36 | initiales | cercle | 12,5 | `dashboard.rs` |
| Élément de navigation | 38 | pleine largeur | 12 (`NAV_RADIUS`) | 14 | `app.rs` |
| Bouton d'action latéral | 46 | pleine largeur | 14 | 14 | `app.rs` |
| Interrupteur (`toggle`) | 42 × 24 | bouton : marge 3, rayon 9 | 12 | — | `theme.rs` |
| Sélecteur de thème | barre 32 + marge 3 ; segment 32 | 3 segments, 2 px d'écart, icône 15 | barre 12, segment 9 | 12,5 | `app.rs` |
| Champ de texte | hauteur egui par défaut | pleine largeur | 10 | 14,5 (corps) | `theme.rs`, `app.rs` |
| Champ de recherche | marge 12 × 7 | pleine largeur, icône 16, croix 18 | 10 | 14,5 | `dashboard.rs` |
| Ligne de liste (dossiers, appareils, journal) | non fixée | marge cadre 2 × 2 (aperçu dossier 2 × 4) | — | 15,5 (nom), 12 (détails) | `dashboard.rs` |
| Carte | non fixée | marge 20, pleine largeur | 18 | — | `theme.rs` |
| Tag / badge | non fixée | marge 7 × 2 | 7 | 11, gras | `dashboard.rs` |
| Pastille de temps | non fixée | marge 7 × 3 | 6 | 11,5 monospace | `dashboard.rs` |
| Barre de progression | 6 | pleine largeur, remplissage min 6 | 3 | — | `dashboard.rs` |
| Tuile d'action | 92 × 66 | icône 20 à 24 px du haut | 14 | 11,5 | `dashboard.rs` |
| Échantillon d'accent | 26 × 26 | anneau 2 px (sélection / survol) | 13 | — | `app.rs` |
| Échantillon de couleur actuel | 22 × 22 | — | 6 | — | `app.rs` |
| Fenêtre modale (`editor_modal`) | largeur `screen − 120` bornée 360–820 ; hauteur max `screen − 40 − 24` | marge 20 | 18 | — | `dashboard.rs` |
| QR code | 260 × 260 | zone calme 2 modules | 6 | — | `dashboard.rs` |

## Mise en page

- Fenêtre : 1040 × 720 par défaut, minimum 760 × 520 (`st-desktop/src/main.rs`).
- Barre latérale : 216 px fixes, non redimensionnable, fond = fond de page, marge 18/14/20/16.
- Zone centrale : marge 28/28/24/18, fond = fond de page, en-tête puis 18 px, puis contenu
  défilant. En réglages : pastilles de raccourcis (34 px) puis 12 px puis contenu.
- Cartes : toujours la largeur disponible de la page ; pas de largeur maximale de contenu.
- Aperçu : 2 colonnes à partir de 660 px de largeur disponible (fenêtre d'environ 932 px
  avec la barre latérale de 216 px et les marges), empilées en dessous.
- Pages Dossiers / Appareils : texte d'introduction 13 px, 14 px, champ de recherche, 12 px,
  puis une seule carte listant les lignes.
- Modales : largeur adaptative `screen − 120` bornée 360–820, hauteur `screen − 64` bornée
  par un minimum de 240 ; contenu défilant si nécessaire. Échap annule ou ferme.
- Pas de points de rupture supplémentaires, pas de zone de sécurité particulière.

## Mouvement

- Seule animation explicite : l'interrupteur (`toggle`) utilise
  `animate_bool_responsive` (courbe `cubic_out`, durée = `animation_time` d'egui, valeur par
  défaut de la version 0.38.1 : 0,2 s ; non modifiée dans le code).
- Indicateurs de chargement : `egui::Spinner::new()` (taille et animation par défaut d'egui),
  utilisés pour la connexion, le journal, l'enregistrement des modales et le test de
  connexion.
- Survol et pression : changement de couleur immédiat, sans interpolation ; curseur main
  (`PointingHand`) sur les contrôles cliquables.
- Ouverture / fermeture des modales, des menus et changement de page : sans transition.
- Aucun token de durée, aucune courbe personnalisée, aucune gestion du « mouvement réduit »
  dans le code.

## Voix et textes

- Langue : français. Adresse à l'utilisateur au tutoiement (« tu », « ton dossier »).
- Libellés d'action à l'infinitif ou à l'impératif court : « Tout analyser », « Voir tout »,
  « Modifier », « Réessayer », « Enregistrer », « Annuler », « Fermer ».
- Ponctuation : guillemets français « », points de suspension …, virgule décimale.
- Nombres : tailles et débits via `format_rate` / `format_size` ; pourcentages arrondis à
  l'entier ; heures locales `HH:MM:SS`.
- Les textes d'aide expliquent une conséquence ou une contrainte (« les fichiers sur le
  disque ne sont pas supprimés »), pas seulement le libellé.

## Interdits et choix intentionnels

- Pas de fichiers image ni de police d'icônes : toutes les icônes sont peintes.
- Les valeurs de style du dépôt de référence « Course Sync » sont reprises comme références
  visuelles ; aucun code n'en est copié.
- Textes sélectionnables à la souris et copiables avec Ctrl+C (`selectable_labels = true`).
- Pas de couleur littérale hors des tokens listés ci-dessus (sauf `GRAY`, blanc, noir et
  alphas listés).

## Correspondance dans le code

| Élément | Fichier |
| --- | --- |
| Couleurs, tokens, `apply`, `card`, `card_shadow`, `pill_button`, `toggle` | `syncthingtray-rs/crates/st-ui/src/theme.rs` |
| Icônes peintes, `icon_tile`, `brand`, `round_button` | `syncthingtray-rs/crates/st-ui/src/icons.rs` |
| Fenêtre, taille initiale, police système | `syncthingtray-rs/crates/st-desktop/src/main.rs` |
| Barre latérale, navigation, réglages, assistant, À propos | `syncthingtray-rs/crates/st-ui/src/app.rs` |
| En-tête, aperçu, listes, modales, tons, badges, barre de progression | `syncthingtray-rs/crates/st-ui/src/dashboard.rs` |

## Écarts

Contradictions constatées dans le code, non corrigées.

| # | Règle | Écart constaté | Source |
| --- | --- | --- | --- |
| 1 | Échelle typographique fermée | Le style egui ne définit que 5 tailles (26 / 14,5 / 14 / 12 / 12,5), mais les écrans utilisent 17 tailles en littéraux (11 à 28) via `RichText::size` et `FontId`. Les styles `Heading`, `Button`, `Small` sont contournés. | `theme.rs` `apply`, `app.rs`, `dashboard.rs` |
| 2 | Rôles de titres | Deux tailles de titre de carte coexistent : 16 (cartes de l'aperçu, `Actions rapides`, `Erreurs`, `Téléchargements`, `Messages récents`, titres des modales) et 17 (`card_title` de la page À propos). Les titres de page utilisent 26 en littéral au lieu de `TextStyle::Heading`. | `dashboard.rs`, `app.rs` |
| 3 | Polices | Une seule graisse est chargée ; `strong()` ne change pas de police. La police système n'est ajoutée qu'à la famille proportionnelle ; le monospace reste la police intégrée d'egui. | `st-desktop/src/main.rs`, `theme.rs` |
| 4 | Arrondis fermés | 11 rayons différents sont utilisés (3, 6, 7, 8, 9, 10, 12, 13, 14, 18, et 30 % dynamique) alors que seuls `CARD_RADIUS`, `BUTTON_RADIUS`, `NAV_RADIUS` sont des constantes. La tuile d'icône varie entre 10 et 13 selon sa taille. | `theme.rs`, `app.rs`, `dashboard.rs`, `icons.rs` |
| 5 | Familles de boutons | Deux familles coexistent : `pill_button` (34 px, 5 variantes, utilisé aussi dans les modales) et `egui::Button` natif (32 px + padding, utilisé pour les menus contextuels, « Détecter », les listes de choix, etc.). Les grands boutons d'accent de l'assistant sont encore recréés avec `fill(accent)`, texte blanc, 34 px et arrondi 10. | `theme.rs`, `app.rs`, `dashboard.rs` |
| 6 | Texte sur accent | `pill_button` choisit le texte avec `on_accent()` (foncé sur accent clair), mais les grands boutons d'accent de l'assistant forcent `Color32::WHITE`. Avec les accents clairs proposés (`#eab308`, `#8ab4f8`, etc.), le contraste n'est plus garanti. | `app.rs` (assistant) |
| 7 | Hauteurs de contrôles | 32 (`interact_size.y`), 34 (pilules et grands boutons), 36 (boutons ronds, avatar), 38 (navigation), 46 (action latérale), 32 + marge 3 (sélecteur de thème). Dans l'en-tête, les pilules de 34 px et les contrôles ronds de 36 px sont centrés (`Align::Center`). | `theme.rs`, `icons.rs`, `app.rs`, `dashboard.rs` |
| 8 | Échelle d'espacements | 15 valeurs servent d'espacement (1 à 28 px) sans échelle fermée. Tous les séparateurs de lignes valent 12 px (`row_divider`) ; la marge des modales et des cartes est 20 ; la barre latérale utilise 18/14/20/16 et la zone centrale 28/28/24/18. | `app.rs`, `dashboard.rs`, `theme.rs` |
| 9 | Constantes dupliquées | `CARD_GAP = 12` est défini deux fois, dans `app.rs` et `dashboard.rs`. | `app.rs`, `dashboard.rs` |
| 10 | Couleurs hors tokens | La palette `Tone` (5 tons × 4 couleurs) est définie dans `dashboard.rs`, pas dans `theme.rs`. Les couleurs de l'interrupteur éteint, le gris neutre (`GRAY`), le blanc et le noir sont aussi des littéraux locaux. | `dashboard.rs`, `theme.rs` |
| 11 | Teintes d'accent | Plus de quinze facteurs `gamma_multiply` différents (0,06 à 0,55) remplacent des tokens de teinte nommés ; la même intention (survol, fond doux) varie d'un composant à l'autre. | `theme.rs`, `app.rs`, `dashboard.rs`, `icons.rs` |
| 12 | Contraste du texte atténué | `#667386` sur le fond de page donne 4,41:1 et sur le fond doux 4,28:1, sous le seuil de 4,5:1 pour du texte normal. Le texte atténué est aussi utilisé en 11 et 11,5 px (barre latérale, méta). | `theme.rs`, `app.rs`, `dashboard.rs` |
| 13 | Contraste des couleurs d'état | `SECONDARY` (#1fa971) sur blanc = 3,01:1 et `ERROR` (#e5484d) sur blanc = 3,91:1 (3,88:1 sur la surface sombre) ; ces couleurs servent de couleur de texte (messages de test, erreurs, identifiant copié). `WARNING` (#e09422) sur blanc = 2,49:1. | `theme.rs`, `app.rs`, `dashboard.rs` |
| 14 | Tailles de tuiles d'icônes | Trois tailles de tuile (36, 44, et 56 pour le logo) ; le rapport icône/tuile change aussi (52 % pour une tuile, 50 % pour un rond d'état, 64 % pour le logo). | `dashboard.rs`, `app.rs`, `icons.rs` |
| 15 | Ombres | Trois systèmes coexistent : `card_shadow` (2 réglages), `window_shadow` / `popup_shadow` (2 réglages chacun), et une ombre manuelle en deux rectangles pour le bouton latéral. | `theme.rs`, `app.rs` |
| 16 | Mouvement | Aucune durée ni courbe n'est définie comme token ; seul l'interrupteur anime (0,2 s par défaut d'egui, `cubic_out`). Les survols, pressions, modales et changements de page sont instantanés. Le mouvement réduit n'est pas géré. | `theme.rs`, `dashboard.rs`, `app.rs` |
| 17 | Clavier et focus | Les contrôles peints à la main (pilules, navigation, tuiles, boutons ronds, avatar, bouton latéral, sélecteur de thème, pastilles d'accent) n'ont pas d'état de focus ni d'activation clavier, contrairement aux contrôles egui natifs. | `theme.rs`, `app.rs`, `dashboard.rs`, `icons.rs` |
| 18 | Documentation | Le `syncthingtray-rs/README.md` annonce encore `#f4f6fb`, `#e6eaf2` et `#2f6bf5` comme couleurs de référence, alors que le code utilise `#f3f5f8`, `#dce2eb` et `#2864c5`. | `syncthingtray-rs/README.md`, `theme.rs` |
| 19 | Largeur et colonnes | Le seuil de 660 px s'applique à la largeur disponible de la zone centrale : avec la barre latérale de 216 px et les marges de 28 px, les deux colonnes n'apparaissent qu'à partir d'une fenêtre d'environ 932 px. Aucune largeur maximale de contenu n'est définie pour les grandes fenêtres. | `dashboard.rs`, `app.rs` |
