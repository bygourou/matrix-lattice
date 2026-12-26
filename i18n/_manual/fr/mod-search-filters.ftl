# Search filters
mod-search-filters = Filtres de recherche
mod-search-filters-description = Filtrez la recherche avec from:, in:, has:, before: et after:. Une recherche avec des filtres ne porte que sur l’index de recherche de cet appareil, pas sur le serveur.

## The filters
mod-search-filters-idle = Saisissez des mots et appuyez sur Entrée. Des filtres comme from:, in:, has:, before: et after: précisent la recherche ; ils marchent aussi sans mots.
mod-search-filters-add = Ajouter un filtre :
mod-search-filters-from = De
mod-search-filters-in = Dans
mod-search-filters-has = Contient
mod-search-filters-before = Avant
mod-search-filters-after = Depuis
mod-search-filters-me = moi
mod-search-filters-has-image = image
mod-search-filters-has-file = fichier
mod-search-filters-has-video = vidéo
mod-search-filters-has-audio = audio
mod-search-filters-has-link = lien
mod-search-filters-day-today = aujourd’hui
mod-search-filters-day-yesterday = hier
mod-search-filters-day-week = il y a une semaine
mod-search-filters-day-month = il y a 30 jours

## Chips
mod-search-filters-chip-from = De : { $name }
mod-search-filters-chip-in = Dans : { $name }
mod-search-filters-chip-has = Contient : { $kind }
mod-search-filters-chip-before = Avant le { $date }
mod-search-filters-chip-after = Depuis le { $date }
mod-search-filters-remove = Retirer le filtre « { $filter } »

## Suggestions
mod-search-filters-which-person = Plusieurs personnes portent ce nom. Choisissez :
mod-search-filters-which-room = Plusieurs salons portent ce nom. Choisissez :
mod-search-filters-more = Il y en a d’autres : continuez à écrire pour réduire la liste.
mod-search-filters-no-match = Aucune correspondance sur cet appareil.
mod-search-filters-date-help = Ou saisissez une date : 2026-03-31. « before » exclut ce jour, « after » l’inclut.

## What is wrong
mod-search-filters-no-value = Écrivez une valeur juste après « { $filter } », sans espace.
mod-search-filters-bad-date = « { $value } » n’est pas une date. Écrivez-la sous la forme 2026-03-31, ou aujourd’hui ou hier.
mod-search-filters-bad-has = « has: » ne connaît pas « { $value } ». Il accepte image, fichier, vidéo, audio ou lien.
mod-search-filters-unknown-person-here = Cet appareil ne connaît personne du nom de « { $name } » dans ce salon. Cherchez dans tous les salons, ou saisissez un identifiant complet comme @nom:example.org.
mod-search-filters-unknown-person = Cet appareil ne connaît personne du nom de « { $name } ». Vous pouvez saisir un identifiant complet comme @nom:example.org.
mod-search-filters-unknown-room = Vous n’êtes dans aucun salon du nom de « { $name } ».
mod-search-filters-no-open-room = « in:this » demande un salon ouvert. Ouvrez-en un, ou saisissez le nom d’un salon.
mod-search-filters-empty-range = Ces dates ne laissent rien entre elles : « after » doit être plus ancien que « before ».
mod-search-filters-lookup-failed = Le nom n’a pas pu être recherché. Appuyez sur Entrée pour réessayer.

## Results
mod-search-filters-covers = Les filtres ne cherchent que dans l’index de cet appareil : les messages reçus ici, et jusqu’à environ 2 000 plus anciens par salon.
mod-search-filters-covers-since = Les filtres ne cherchent que dans l’index de cet appareil, qui remonte au { $date } dans ce salon.
mod-search-filters-still-indexing = D’anciens messages sont encore en cours d’ajout ({ $done } salons sur { $total }).
mod-search-filters-no-results = Aucun message de cet appareil ne correspond à ces filtres.
mod-search-filters-index-off = Les filtres ont besoin de l’index de recherche de cet appareil, qui est désactivé. Activez-le, ou retirez les filtres pour chercher sans lui.
mod-search-filters-no-index = Les filtres ont besoin d’un index de recherche, que cette version de l’application n’a pas. Retirez les filtres pour chercher sur le serveur.
mod-search-filters-nothing-yet = Rien trouvé jusqu’au { $date }.
mod-search-filters-looked-back = Recherche effectuée jusqu’au { $date }.
mod-search-filters-further = Chercher plus loin
