w6-placeholder = W6

## auth (6.1)
auth-checking = Vérification du serveur…
auth-homeserver = Serveur d’accueil
auth-no-flows = Le serveur ne propose aucune méthode de connexion.
auth-error-password = Mot de passe incorrect.
auth-error-network = Impossible de joindre le serveur.
auth-error-account-open = Ce compte est déjà connecté.
auth-error-other = Une erreur est survenue. Veuillez réessayer.
auth-picker-title = Choisissez un serveur
auth-picker-hint = Saisissez un nom de serveur, comme matrix.org, ou l’adresse d’un serveur d’accueil.
auth-picker-invalid = Cela ne ressemble pas à une adresse de serveur valide.
auth-picker-label = Nom ou URL du serveur
auth-browser-title = Rendez-vous dans votre navigateur pour terminer la connexion
auth-browser-body = Terminez la connexion dans votre navigateur. Cet écran continue une fois l’opération terminée.
auth-browser-failed-title = Impossible d’ouvrir votre navigateur
auth-browser-failed-body = Ouvrez ce lien dans votre navigateur pour continuer la connexion.
auth-signed-in-as = Connecté en tant que { $user }

## shell (6.2)
shell-banner-enter-recovery-key = Saisissez la clé de récupération.

## room list (6.3a)
w6-room-list-filter-unread = Non lus
w6-room-list-filter-mentions = Mentions
w6-room-list-filter-low-priority = Priorité basse
w6-room-list-sort-name = A-Z
w6-room-list-compose-start-chat = Démarrer une nouvelle discussion
w6-room-list-compose-explore = Explorer les salons publics
w6-room-list-menu-remove-favourite = Retirer des favoris
w6-room-list-menu-low-priority = Priorité basse
w6-room-list-menu-notifications = Notifications
w6-room-list-menu-remove-low-priority = Retirer de la priorité basse
w6-room-list-leave-title = Quitter le salon ?
w6-room-list-leave-body = Voulez-vous vraiment quitter { $room } ?
w6-room-list-leave-forget = Oublier aussi ce salon
w6-quick-switcher-error = Impossible d’ouvrir cet élément. Veuillez réessayer.
w6-quick-switcher-alias-members = { $alias } · { $members }
w6-quick-switcher-recently-viewed = Consultés récemment
w6-quick-switcher-recent-searches = Recherches récentes
w6-quick-switcher-clear = Effacer
w6-quick-switcher-search-for = Rechercher
w6-quick-switcher-search-for-query = Rechercher « { $query } »
w6-quick-switcher-public-spaces = Espaces publics
w6-quick-switcher-messages = Messages

## room view (6.4a)
w6-room-no-room = Aucun salon sélectionné
w6-room-calls-unavailable = Les appels ne sont pas encore disponibles
w6-room-jump-unread = Aller au premier message non lu
w6-room-jump-bottom = Aller aux messages les plus récents
w6-room-typing-one = { $name } est en train d’écrire…
w6-room-typing-two = { $first } et { $second } sont en train d’écrire…
w6-room-typing-many =
    { $first } et { $count ->
        [one] 1 autre
       *[other] { $count } autres
    } sont en train d’écrire…
w6-room-invited-by = Invité par
w6-room-loading-invite = Chargement de l’invitation…
w6-room-requested = Vous avez demandé à rejoindre ce salon
w6-room-banned = Vous avez été banni de ce salon
w6-room-forget = Oublier le salon
w6-room-banned-by = Vous avez été banni de { $room } par { $actor }
w6-room-removed-by = Vous avez été expulsé de { $room } par { $actor }
w6-room-removal-reason = Motif : { $reason }
w6-room-error-invite = Impossible de charger cette invitation.
w6-room-error-action = La demande a échoué. Réessayez.

## app wiring (6.4a)
w6-app-quick-switcher = Sélecteur rapide
w6-app-files-pick-title = Choisissez les fichiers à joindre
w6-app-avatar-pick-title = Choisissez une image pour le salon
w6-app-avatar-unreadable = Ce fichier ne peut pas être utilisé comme image de salon.
w6-app-save-media-title = Enregistrer le fichier
w6-app-save-media-done = { $name } enregistré
w6-app-save-media-failed = Le fichier n’a pas pu être enregistré.
w6-app-recovery-key-save-title = Enregistrer la clé de récupération
w6-app-recovery-key-saved = La clé de récupération a été enregistrée dans un fichier. Conservez ce fichier en lieu sûr.
w6-app-recovery-key-failed = La clé de récupération n’a pas pu être enregistrée.
w6-app-files-unreadable = Ces fichiers n’ont pas pu être joints (illisibles ou de plus de 100 Mo) : { $names }
w6-app-verify-request = Demande de vérification de { $from }

## state, UTD and redacted tiles (6.4b2)
# Phrases d’état, un message par phrase. `$user` est la cible de l’événement, `$actor` celui qui
# l’a effectué. Les noms sont remplis par le code.
w6-tile-accepted-invite = { $user } a accepté l’invitation
w6-tile-withdrew-invite = { $actor } a retiré l’invitation de { $user }
w6-tile-banned = { $actor } a banni { $user }
w6-tile-removed-and-banned = { $actor } a expulsé et banni { $user }
w6-tile-knocked = { $user } a demandé à rejoindre le salon
w6-tile-knock-accepted = { $actor } a accepté la demande d’adhésion de { $user }
w6-tile-knock-withdrawn = { $user } a retiré sa demande d’adhésion
w6-tile-knock-denied = { $actor } a refusé la demande d’adhésion de { $user }
w6-tile-membership-changed = { $actor } a modifié l’adhésion de { $user }
w6-tile-display-name-removed = { $user } a supprimé son nom d’affichage
w6-tile-name-and-avatar-changed = { $user } a changé son nom d’affichage en { $name } et sa photo de profil
w6-tile-name-and-avatar-removed = { $user } a changé son nom d’affichage en { $name } et supprimé sa photo de profil
w6-tile-name-removed-and-avatar-changed = { $user } a supprimé son nom d’affichage et changé sa photo de profil
w6-tile-name-removed-and-avatar-removed = { $user } a supprimé son nom d’affichage et sa photo de profil
w6-tile-profile-changed = { $user } a modifié son profil
w6-tile-name-changed = { $actor } a changé le nom du salon en { $name }
w6-tile-name-removed = { $actor } a supprimé le nom du salon
w6-tile-topic-changed = { $actor } a changé le sujet en { $topic }
w6-tile-topic-removed = { $actor } a supprimé le sujet du salon
w6-tile-room-avatar-changed = { $actor } a changé l’image du salon
w6-tile-room-avatar-removed = { $actor } a supprimé l’image du salon
w6-tile-alias-changed = { $actor } a défini l’adresse principale de ce salon sur { $alias }
w6-tile-alias-removed = { $actor } a supprimé l’adresse principale de ce salon
w6-tile-created = { $actor } a créé et configuré le salon
w6-tile-encryption-enabled = { $actor } a activé le chiffrement de bout en bout
w6-tile-settings-changed = { $actor } a modifié les paramètres du salon
w6-tile-upgraded = { $actor } a mis à niveau ce salon vers une nouvelle version
# Résumé d’une série : « 5 changements d’adhésion : Alice et 2 autres ont rejoint, Bob a quitté ». Un message par
# type de changement. `$count` est le nombre d’utilisateurs, `$first` le premier, `$second` le deuxième
# (utilisé quand il y en a deux), `$others` les utilisateurs après le premier (`$count` moins un).
w6-tile-summary = { $count } changements d’adhésion : { $details }
w6-tile-summary-separator = {", "}
w6-tile-summary-joined =
    { $count ->
        [one] { $first } a rejoint
        [2] { $first } et { $second } ont rejoint
       *[other] { $first } et { $others } autres ont rejoint
    }
w6-tile-summary-left =
    { $count ->
        [one] { $first } a quitté
        [2] { $first } et { $second } ont quitté
       *[other] { $first } et { $others } autres ont quitté
    }
w6-tile-summary-invited =
    { $count ->
        [one] { $first } a été invité
        [2] { $first } et { $second } ont été invités
       *[other] { $first } et { $others } autres ont été invités
    }
w6-tile-summary-accepted =
    { $count ->
        [one] { $first } a accepté l’invitation
        [2] { $first } et { $second } ont accepté l’invitation
       *[other] { $first } et { $others } autres ont accepté l’invitation
    }
w6-tile-summary-rejected =
    { $count ->
        [one] { $first } a refusé l’invitation
        [2] { $first } et { $second } ont refusé l’invitation
       *[other] { $first } et { $others } autres ont refusé l’invitation
    }
w6-tile-summary-revoked =
    { $count ->
        [one] { $first } a vu son invitation retirée
        [2] { $first } et { $second } ont vu leur invitation retirée
       *[other] { $first } et { $others } autres ont vu leur invitation retirée
    }
w6-tile-summary-removed =
    { $count ->
        [one] { $first } a été expulsé
        [2] { $first } et { $second } ont été expulsés
       *[other] { $first } et { $others } autres ont été expulsés
    }
w6-tile-summary-banned =
    { $count ->
        [one] { $first } a été banni
        [2] { $first } et { $second } ont été bannis
       *[other] { $first } et { $others } autres ont été bannis
    }
w6-tile-summary-unbanned =
    { $count ->
        [one] { $first } a été débanni
        [2] { $first } et { $second } ont été débannis
       *[other] { $first } et { $others } autres ont été débannis
    }
w6-tile-summary-removed-and-banned =
    { $count ->
        [one] { $first } a été expulsé et banni
        [2] { $first } et { $second } ont été expulsés et bannis
       *[other] { $first } et { $others } autres ont été expulsés et bannis
    }
w6-tile-summary-knocked =
    { $count ->
        [one] { $first } a demandé à rejoindre
        [2] { $first } et { $second } ont demandé à rejoindre
       *[other] { $first } et { $others } autres ont demandé à rejoindre
    }
w6-tile-summary-knock-withdrawn =
    { $count ->
        [one] { $first } a retiré sa demande d’adhésion
        [2] { $first } et { $second } ont retiré leur demande d’adhésion
       *[other] { $first } et { $others } autres ont retiré leur demande d’adhésion
    }
w6-tile-summary-knock-accepted =
    { $count ->
        [one] { $first } a vu sa demande d’adhésion acceptée
        [2] { $first } et { $second } ont vu leur demande d’adhésion acceptée
       *[other] { $first } et { $others } autres ont vu leur demande d’adhésion acceptée
    }
w6-tile-summary-knock-denied =
    { $count ->
        [one] { $first } a vu sa demande d’adhésion refusée
        [2] { $first } et { $second } ont vu leur demande d’adhésion refusée
       *[other] { $first } et { $others } autres ont vu leur demande d’adhésion refusée
    }
w6-tile-summary-membership =
    { $count ->
        [one] { $first } a modifié son adhésion
        [2] { $first } et { $second } ont modifié leur adhésion
       *[other] { $first } et { $others } autres ont modifié leur adhésion
    }
w6-tile-summary-profile =
    { $count ->
        [one] { $first } a modifié son profil
        [2] { $first } et { $second } ont modifié leur profil
       *[other] { $first } et { $others } autres ont modifié leur profil
    }
w6-tile-utd-sent-before-joined = Vous n’avez pas accès à ce message
w6-tile-utd-historical-no-backup = Les messages anciens ne sont pas disponibles sur cet appareil
w6-tile-utd-historical-unverified-device = Vous devez vérifier cet appareil pour accéder aux messages anciens
w6-tile-utd-withheld-unverified-device = L’expéditeur vous a empêché de recevoir ce message, car votre appareil n’est pas vérifié
w6-tile-utd-unsigned-device = Envoyé depuis un appareil non sécurisé.
w6-tile-unsupported = Événement non pris en charge
w6-tile-timeline-start = C’est le début du salon
w6-tile-read-marker = Nouveaux messages
# Substitut du message (remplacé par 6.4b1).
w6-tile-image = [image]
w6-tile-file = [fichier]

## tile actions (6.4c1)
w6-actions-react-thumbs-up = Réagir avec le pouce levé
w6-actions-react-heart = Réagir avec un cœur
w6-actions-react-laugh = Réagir avec un visage qui rit
w6-actions-copy-text = Copier le texte
w6-actions-remove-title = Supprimer le message ?
w6-actions-remove-body = Vous êtes sur le point de supprimer ce message. Cette action est irréversible.

## verification and recovery (6.6)
w6-verify-title = Vérifier cette session
w6-verify-emoji-title = Comparer les emojis
w6-verify-choose = Vérifiez cette session depuis un autre appareil ou avec votre clé de récupération.
w6-verify-with-device = Vérifier avec un autre appareil
w6-verify-waiting = En attente d’acceptation sur l’autre appareil…
w6-verify-working = En cours…
w6-verify-emoji-intro = Vérifiez que l’autre appareil affiche les mêmes emojis, dans le même ordre.
w6-verify-decimals-intro = Vérifiez que l’autre appareil affiche les mêmes nombres.
w6-verify-decimals = { $first } { $second } { $third }
w6-verify-done = Cette session est vérifiée.
w6-verify-mismatched = Les emojis ne correspondent pas. Quelqu’un tente peut-être d’intercepter la vérification. Ne poursuivez pas et vérifiez à nouveau l’autre appareil.
w6-verify-cancelled-by-us = Vous avez annulé la vérification.
w6-verify-cancelled-simultaneous = Les deux appareils ont lancé une vérification en même temps. Relancez-la depuis un seul appareil.
w6-verify-cancelled-by-them = L’autre partie a annulé la vérification.
w6-verify-cancelled-timeout = La vérification a expiré.
w6-verify-cancelled-unknown-transaction = L’autre appareil n’a pas reconnu cette vérification.
w6-verify-cancelled-unknown-method = L’autre appareil ne prend pas en charge cette méthode de vérification.
w6-verify-cancelled-unexpected-message = La vérification a échoué car un message est arrivé dans le désordre.
w6-verify-cancelled-key-mismatch = Les clés de chiffrement ne correspondaient pas.
w6-verify-cancelled-user-mismatch = La vérification concernait un autre utilisateur.
w6-verify-cancelled-invalid-message = Le message de vérification n’était pas valide.
w6-verify-cancelled-accepted = La demande a été acceptée par un autre appareil.
w6-verify-cancelled-mismatched-commitment = Les clés de vérification ne correspondaient pas à l’engagement.
w6-verify-cancelled-mismatched-sas = Les emojis ne correspondaient pas.
w6-verify-ended = La vérification s’est terminée.
w6-verify-try-again = Réessayer
w6-verify-failed = Une erreur est survenue. Réessayez.
w6-recovery-enter-intro = Saisissez votre clé de récupération pour déverrouiller vos messages chiffrés sur cette session.
w6-recovery-key-invalid = Cette clé de récupération n’est pas valide. Vérifiez-la et réessayez.
w6-recovery-set-up-title = Configurer la récupération
w6-recovery-progress-starting = Démarrage…
w6-recovery-progress-backup = Création de la sauvegarde des clés…
w6-recovery-progress-key = Création de la clé de récupération…
w6-recovery-progress-upload = Sauvegarde des clés : { $uploaded } sur { $total }
w6-recovery-key-intro = Conservez cette clé en lieu sûr. Vous en aurez besoin pour récupérer vos messages si vous perdez l’accès à vos appareils. Elle n’est affichée qu’une seule fois.
w6-recovery-done = Je l’ai enregistrée
w6-recovery-key-other = La clé de récupération n’a pas pu être vérifiée. Réessayez.
w6-recovery-failed = Une erreur est survenue pendant la récupération. Fermez cette fenêtre et réessayez.
w6-recovery-reset-title = Réinitialiser l’identité
w6-recovery-reset-password-intro = Confirmez votre mot de passe pour réinitialiser votre identité de chiffrement.
w6-recovery-wrong-password = Mot de passe incorrect. Réessayez.
w6-recovery-reset-browser-intro = Poursuivez la réinitialisation dans votre navigateur, puis revenez ici.
w6-recovery-accepted = Clé de récupération acceptée. Vos messages chiffrés peuvent désormais être lus.
w6-recovery-reset-done = Votre identité de chiffrement a été réinitialisée.

# Décorations de tuile (6.4c2) : aperçu de réponse, marqueur de modification, bouclier, réactions, état d’envoi, accusés de lecture.
w6-deco-reply-unloaded = En réponse à un message
w6-deco-edited = (modifié)
w6-deco-media-image = Image
w6-deco-media-video = Vidéo
w6-deco-media-audio = Audio
w6-deco-media-file = Fichier
w6-deco-media-prefix = { $prefix } : { $preview }
w6-deco-sending = Envoi en cours…
w6-deco-uploading = Envoi en cours : { $percent } %
w6-deco-separator = {", "}
w6-deco-reactions-more =
    { $count ->
        [one] et { $count } autre
       *[other] et { $count } autres
    }
w6-deco-receipts-more = +{ $count }
w6-deco-shield-authenticity = L’authenticité de ce message chiffré ne peut pas être garantie sur cet appareil.
w6-deco-shield-unverified-identity = Chiffré par un utilisateur que vous n’avez pas vérifié.
w6-deco-shield-verification-violation = Chiffré par un utilisateur dont l’identité a changé après votre vérification.
w6-deco-shield-mismatched-sender = L’expéditeur ne correspond pas à l’appareil qui a envoyé ce message.
w6-deco-shield-sent-in-clear = Envoyé en clair.

## Composer (6.5a)
w6-composer-replying-to = Réponse à { $name }
w6-composer-editing = Modification du message
w6-composer-attach-voice = Message vocal
w6-composer-more-options = Plus d’options
w6-composer-thread-no-files = Les fichiers ne peuvent pas encore être envoyés dans un fil de discussion.

## 6.5b composer extras (autocomplete, emoji picker, attach menu)
w6-composer-cmd-me = Envoyer une action

## 6.7 right panel
w6-panel-filter = Filtrer les membres
w6-panel-no-matches = Aucun membre ne correspond à ce filtre
w6-panel-error-action = L’action a échoué. Réessayez.
w6-panel-security = Sécurité

## 6.8 thread view
w6-thread-close = Fermer le fil de discussion
w6-thread-loading = Chargement du fil de discussion…
w6-thread-load-failed = Le fil de discussion n’a pas pu être chargé.
w6-thread-empty = Aucune réponse pour le moment.
w6-panel-pinned-count =
    { $count ->
        [one] 1 message épinglé
       *[other] { $count } messages épinglés
    }
w6-panel-pinned-loading = Chargement des messages épinglés…
w6-panel-pinned-failed = Échec du chargement des messages épinglés
w6-panel-pinned-empty = Aucun message épinglé
w6-panel-pinned-unavailable = Message indisponible
w6-panel-extensions-placeholder = Les extensions ne sont pas encore disponibles.
w6-panel-confirm-kick = Retirer { $name } du salon ?
w6-panel-confirm-ban = Bannir { $name } du salon ?
w6-room-roles-loading = Chargement des autorisations…
w6-room-roles-load-failed = Échec du chargement des autorisations.
w6-room-notif-loading = Chargement des paramètres de notification…
w6-room-notif-load-failed = Échec du chargement des paramètres de notification.
w6-user-settings-notif-desktop-session = Activer les notifications de bureau pour cette session
w6-room-notif-error = Le paramètre de notification n’a pas pu être modifié. Réessayez.
w6-room-notif-mentions = @mentions et mots-clés
w6-spaces-join-failed = Impossible de rejoindre ce salon. Réessayez.
w6-spaces-load-more = Charger plus
w6-spaces-empty = Aucun salon dans cet espace.
w6-spaces-loading = Chargement des salons…
w6-spaces-leave-confirm = Quitter { $name } ?
w6-spaces-leave-failed = Échec de la sortie de l’espace

## 6.11a room settings dialog: shell, General, Security & Privacy, Advanced
w6-room-settings-bridges-empty = Aucun pont n’est connecté à ce salon.
w6-room-settings-load-failed = Échec du chargement des paramètres du salon.
w6-room-settings-error = La modification n’a pas pu être enregistrée. Réessayez.
w6-room-settings-topic = Sujet
w6-room-settings-url-previews = Afficher les aperçus des liens dans ce salon
w6-room-settings-addresses = Adresses
w6-room-settings-published = Publié dans l’annuaire des salons
w6-room-settings-alias-placeholder = #address:server
w6-room-settings-alias-add = Ajouter une adresse
w6-room-settings-alias-invalid = Une adresse est un nom tel que #equipe:serveur, sans espaces.
w6-room-settings-alias-no-server = Impossible d’ajouter une adresse : votre serveur est inconnu.
w6-room-settings-avatar-change = Changer l’image
w6-room-settings-avatar-remove = Supprimer l’image
w6-room-settings-join-title = Qui peut rejoindre
w6-room-settings-join-invite = Personnes invitées uniquement
w6-room-settings-join-restricted = Membres d’autres espaces
w6-room-settings-guest = Autoriser les invités à rejoindre
w6-room-settings-history-title = Visibilité de l’historique
w6-room-settings-history-invited = Membres depuis leur invitation
w6-room-settings-history-joined = Membres depuis leur arrivée
w6-room-settings-encryption-on = Le chiffrement de bout en bout est activé
w6-room-settings-encryption-warning = Le chiffrement ne peut pas être désactivé une fois activé.
w6-room-settings-encryption-enable = Activer le chiffrement
w6-user-settings-tab-extensions = Fonctionnalités
w6-user-settings-account-user-id = Identifiant utilisateur
w6-user-settings-no-user = —
w6-user-settings-soon = Bientôt disponible.
w6-user-settings-keyboard-action = Action
w6-user-settings-keyboard-keys = Touches
w6-user-settings-notif-load-failed = Impossible de charger les paramètres de notification.
w6-user-settings-notif-error = Impossible d’enregistrer la modification. Les paramètres ont été rechargés.
w6-user-settings-notif-default-title = Notifications par défaut
w6-user-settings-notif-direct-messages = Messages directs
w6-user-settings-notif-group-chats = Discussions de groupe
w6-user-settings-notif-user-mentions = Messages qui me mentionnent
w6-user-settings-notif-keyword-placeholder = Ajouter un mot-clé
w6-user-settings-notif-keyword-remove = Retirer { $keyword }
w6-user-settings-notif-email-title = Notifications par e-mail
w6-user-settings-notif-email-none = Aucune adresse e-mail ne reçoit de notifications. La gestion des adresses n’est pas encore disponible.

## user settings: appearance (6.12a)
w6-user-settings-appearance-text-size-title = Taille du texte
w6-user-settings-appearance-text-size-percent = { $percent } %
w6-user-settings-appearance-error = Impossible d’enregistrer la modification.
w6-room-roles-no-privileged-space = Aucun utilisateur n’a de privilège spécifique dans cet espace
