w5-placeholder = W5

# Partagé (W5.3c) : le bouton de fermeture d’une boîte de dialogue ou d’une notification, et son libellé accessible (D27).
# Element : « Fermer ».
w5-server-info-placeholder = Nom ou URL du serveur
w5-server-info-hint = Saisissez un nom de serveur ou l’URL d’un serveur d’accueil pour voir ce qu’il prend en charge.
w5-server-info-checking = Vérification…
w5-server-info-error-network = Impossible de joindre le serveur
w5-server-info-error-other = Une erreur est survenue lors de la vérification du serveur.
w5-server-info-homeserver = Serveur d’accueil
w5-server-info-versions = Prend en charge Matrix
w5-server-info-versions-none = Aucune version de la spécification Matrix n’est indiquée.
w5-server-info-and = et
w5-server-info-more = autres
w5-server-info-login-flows = Connexion
w5-server-info-flows-none = Le serveur ne propose aucune méthode de connexion.
w5-server-info-flow-password = Nom d’utilisateur et mot de passe
w5-server-info-flow-sso = Authentification unique
w5-server-info-sso-none = (aucun fournisseur indiqué)
w5-server-info-flow-token = Jeton de connexion

# Aide et À propos : mention obligatoire de la police d’emojis incluse (CC-BY 4.0).
w5-emoji-attribution = Graphismes des emojis : Twemoji, © Twitter, Inc. et autres contributeurs, sous licence CC-BY 4.0 ; police de Mozilla (twemoji-colr).

# Widgets d’affichage (W5.3a) : le texte affiché à côté d’un indicateur de chargement. Element : « Chargement ».
w5-spinner-label = Chargement

# Zone de saisie (W5.6a) : le texte de la zone de message vide. Même texte que le placeholder_encrypted d’Element (reference/element-web en_EN.json).
w5-composer-attachment-remove = Retirer la pièce jointe
w5-composer-attachments-cancel = Annuler
w5-composer-size-bytes = { $count } o
w5-composer-size-kb = { $count } Ko
w5-composer-size-mb = { $count } Mo

# Zone de saisie (W5.6b) : pourquoi une pièce jointe a été refusée. Affiché à l’utilisateur par l’application.
w5-composer-attach-disabled = La zone de saisie est désactivée, le fichier n’a donc pas été joint.
w5-composer-attach-empty = { $name } est vide et n’a pas été joint.
w5-composer-attach-too-large = { $name } dépasse la limite de { $max } par fichier.
w5-composer-attach-too-many = Un message peut contenir au maximum { $max } pièces jointes.
w5-composer-attach-total-too-large = L’ensemble des pièces jointes dépasserait { $max }.

# Médias (W5.10) : une image qui ne s’affiche pas, le bouton de téléchargement d’une vignette de fichier, et un fichier de taille inconnue. La taille d’un fichier réutilise w5-composer-size-* (o, Ko, Mo).
w5-media-image-failed = Cette image n’a pas pu être affichée.
w5-media-file-unknown-size = Taille inconnue

# Heure locale (ui::widgets::time). Les parties d’une horloge ou d’une date sont passées en arguments,
# pour qu’une langue puisse les réordonner ; le remplissage des minutes par des zéros est fait dans le code.
w5-time-today = Aujourd’hui
w5-time-yesterday = Hier
w5-time-tomorrow = Demain
w5-time-day-at = { $day } à { $time }
w5-time-weekday-date = { $weekday } { $date }
w5-time-am = AM
w5-time-pm = PM
w5-time-clock-24 = { $hour }:{ $minute }
w5-time-clock-24-seconds = { $hour }:{ $minute }:{ $second }
w5-time-clock-12 = { $hour }:{ $minute } { $period }
w5-time-clock-12-seconds = { $hour }:{ $minute }:{ $second } { $period }
w5-time-weekday-sun = dimanche
w5-time-weekday-mon = lundi
w5-time-weekday-tue = mardi
w5-time-weekday-wed = mercredi
w5-time-weekday-thu = jeudi
w5-time-weekday-fri = vendredi
w5-time-weekday-sat = samedi
w5-time-weekday-short-sun = dim.
w5-time-weekday-short-mon = lun.
w5-time-weekday-short-tue = mar.
w5-time-weekday-short-wed = mer.
w5-time-weekday-short-thu = jeu.
w5-time-weekday-short-fri = ven.
w5-time-weekday-short-sat = sam.
w5-time-month-jan = janvier
w5-time-month-feb = février
w5-time-month-mar = mars
w5-time-month-apr = avril
w5-time-month-may = mai
w5-time-month-jun = juin
w5-time-month-jul = juillet
w5-time-month-aug = août
w5-time-month-sep = septembre
w5-time-month-oct = octobre
w5-time-month-nov = novembre
w5-time-month-dec = décembre
w5-time-month-short-jan = janv.
w5-time-month-short-feb = févr.
w5-time-month-short-mar = mars
w5-time-month-short-apr = avr.
w5-time-month-short-may = mai
w5-time-month-short-jun = juin
w5-time-month-short-jul = juil.
w5-time-month-short-aug = août
w5-time-month-short-sep = sept.
w5-time-month-short-oct = oct.
w5-time-month-short-nov = nov.
w5-time-month-short-dec = déc.
w5-time-date-short-year = { $day } { $month } { $year }
w5-time-date-long = { $weekday } { $day } { $month }
w5-time-date-long-year = { $weekday } { $day } { $month } { $year }
w5-time-timestamp-date = { $weekday } { $day } { $month } { $year }
w5-time-timestamp = { $date } à { $time }

# Sélecteur d’emojis (W5.9)
w5-emoji-search = Rechercher un emoji
w5-emoji-no-results = Aucun emoji trouvé
w5-emoji-recent-empty = Les emojis que vous utilisez souvent apparaissent ici
w5-emoji-select-hint = Choisissez un emoji
w5-emoji-shortcode = :{ $name }:
w5-emoji-recent = Fréquemment utilisés
w5-emoji-group-smileys = Smileys et émotions
w5-emoji-group-people = Personnes et corps
w5-emoji-group-animals = Animaux et nature
w5-emoji-group-food = Nourriture et boissons
w5-emoji-group-travel = Voyages et lieux
w5-emoji-group-activities = Activités
w5-emoji-group-objects = Objets
w5-emoji-group-symbols = Symboles
w5-emoji-group-flags = Drapeaux
w5-emoji-tone-default = Teinte de peau par défaut
w5-emoji-tone-1 = Teinte de peau claire
w5-emoji-tone-2 = Teinte de peau moyennement claire
w5-emoji-tone-3 = Teinte de peau moyenne
w5-emoji-tone-4 = Teinte de peau moyennement foncée
w5-emoji-tone-5 = Teinte de peau foncée
w5-test-greeting = Bonjour { $name }
w5-test-count =
    { $count ->
        [one] { $count } élément
       *[other] { $count } éléments
    }

# Colour picker (17.15). The first two are read by assistive tools.
w5-colour-picker-square = { $name } : intensité { $strength } %, luminosité { $brightness } %
w5-colour-picker-hue = { $name } : teinte { $hue }°
w5-colour-picker-code = Code couleur
w5-colour-picker-code-example = Code couleur, par exemple 1e6edc
w5-colour-picker-code-wrong = Ce n’est pas un code couleur. Il contient six chiffres ou lettres de a à f, par exemple 1e6edc.
