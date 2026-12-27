w11-spaces-page-failed = Impossible de charger davantage de salons.
w11-room-list-search = Rechercher
w11-upgrade-invites-failed = { $count ->
    [one] 1 membre n’a pas pu être invité dans le nouveau salon
   *[other] { $count } membres n’ont pas pu être invités dans le nouveau salon
}
w11-spaces-remove-failed = Impossible de retirer ce salon. Réessayez.
w11-spaces-add-filter = Filtrer par nom
w11-spaces-add-none = Aucun salon à ajouter.
w11-spaces-add-failed = Certains salons n’ont pas pu être ajoutés. Réessayez.
w11-spaces-create-failed = Impossible de créer l’espace. Réessayez.
w11-account-load-failed = Impossible de charger votre compte. Réessayez.
w11-account-name-label = Nom affiché
w11-account-name-placeholder = Non défini
w11-account-name-failed = Impossible de modifier le nom affiché. Réessayez.
w11-account-avatar-change = Changer la photo
w11-account-avatar-remove = Supprimer la photo
w11-account-avatar-failed = Impossible de modifier la photo. Réessayez.
w11-account-avatar-pick-title = Choisissez une photo
w11-account-emails-none = Aucune adresse e-mail n’est associée à ce compte.
w11-account-phones-title = Numéros de téléphone
w11-account-emails-refresh-failed = Impossible d’actualiser la liste des adresses.
w11-account-email-remove-ask = Retirer { $address } de ce compte ?
w11-account-email-remove-failed = Impossible de retirer cette adresse. Réessayez.
w11-account-email-add-label = Ajouter une adresse e-mail
w11-account-email-placeholder = nom@example.org
w11-account-email-invalid = Saisissez une adresse e-mail valide.
w11-account-email-add-failed = Impossible d’envoyer le lien de validation. Réessayez.
w11-account-email-sent = Nous avons envoyé un lien à { $address }. Cliquez dessus, puis saisissez votre mot de passe pour ajouter l’adresse.
w11-account-email-confirm = Ajouter l’adresse
w11-account-email-confirm-failed = Impossible d’ajouter l’adresse. Réessayez.
w11-account-password-title = Changer le mot de passe
w11-account-password-new = Nouveau mot de passe
w11-account-password-repeat = Répétez le nouveau mot de passe
w11-account-password-change = Changer le mot de passe
w11-account-password-mismatch = Les nouveaux mots de passe ne correspondent pas.
w11-account-password-changed = Mot de passe modifié. Vos autres appareils ont été déconnectés.
w11-account-password-failed = Impossible de changer le mot de passe. Réessayez.
w11-account-deactivate-title = Désactiver le compte
w11-account-deactivate-text = La désactivation est définitive : vous ne pourrez plus vous connecter, et le compte ne pourra pas être réactivé.
w11-account-deactivate-erase = Demander aussi au serveur d’effacer les messages que j’ai envoyés
w11-account-deactivate-start = Désactiver le compte
w11-account-deactivate-confirm = Désactiver mon compte
w11-account-deactivate-failed = Impossible de désactiver le compte. Réessayez.
w11-panel-threads-loading = Chargement des fils de discussion…
w11-panel-threads-failed = Échec du chargement des fils de discussion
w11-panel-threads-empty = Aucun fil de discussion dans ce salon
w11-panel-threads-empty-hint = Un fil de discussion commence lorsqu’un message reçoit une réponse
w11-panel-threads-mine-empty = Vous n’avez encore répondu à aucun fil de discussion.
w11-panel-threads-unread = Réponses non lues
w11-panel-files-loading = Chargement des fichiers…
w11-panel-files-failed = Échec du chargement des fichiers
w11-panel-files-empty-hint = Les fichiers et images partagés dans le salon apparaissent ici
w11-panel-files-save = Enregistrer le fichier
w11-polls-loading = Chargement des sondages…
w11-polls-failed = Échec du chargement des sondages
w11-polls-empty-active = Aucun sondage en cours
w11-polls-empty-past = Aucun sondage passé
w11-polls-empty-window-active = Aucun sondage en cours au cours des { $days } derniers jours
w11-polls-empty-window-past = Aucun sondage passé au cours des { $days } derniers jours
w11-polls-row-label = { $question }, { $date }
w11-panel-unignore = Ne plus ignorer
w11-security-explain = Les messages de ces utilisateurs sont masqués. Ne plus les ignorer rend de nouveau leurs messages visibles.
w11-security-loading = Chargement des utilisateurs ignorés…
w11-security-load-failed = Impossible de charger les utilisateurs ignorés.
w11-security-unignoring = Arrêt de l’ignorance…
w11-security-unignore-failed = Impossible de ne plus ignorer cet utilisateur. Réessayez.
w11-security-search-loading = Chargement de l’état de la recherche de messages…
w11-security-search-load-failed = Impossible de charger l’état de la recherche de messages.
w11-security-search-save-failed = Le paramètre n’a pas pu être enregistré. Réessayez.
w11-security-search-indexing = Indexation des messages : { $done } salons sur { $total }.
w11-security-search-stats = Salons indexés : { $rooms }. Espace utilisé : { $size }.
w11-security-search-size-kb = { $value } Ko
w11-security-search-size-mb = { $value } Mo
w11-security-search-unreadable = L’index de recherche ne peut pas être ouvert, les messages ne peuvent donc pas être recherchés. Réinitialisez-le pour le reconstruire.
w11-security-search-reset = Réinitialiser l’index de recherche
w11-security-search-reset-failed = L’index de recherche n’a pas pu être réinitialisé. Réessayez.
w11-security-search-reset-warning = La réinitialisation supprime l’index de recherche de cet appareil. Les messages sont ensuite indexés de nouveau, ce qui peut prendre du temps.
w11-security-search-reset-confirm = Réinitialiser
w11-security-cancel = Annuler
w11-logger-cancel-clear = Annuler
w11-security-search-restart = L’index de recherche sera supprimé au redémarrage de { $brand }.
w11-security-bulk-accept = Tout accepter : { $count ->
    [one] 1 invitation
   *[other] { $count } invitations
}
w11-security-bulk-decline = Tout refuser : { $count ->
    [one] 1 invitation
   *[other] { $count } invitations
}
w11-security-bulk-decline-warning = Les invitations refusées sont supprimées. Les personnes qui les ont envoyées ne sont pas ignorées.
w11-security-bulk-decline-confirm = Refuser
w11-security-bulk-working = Réponse aux invitations…
w11-security-bulk-failed = { $count ->
    [one] Une invitation n’a pas pu être traitée.
   *[other] { $count } invitations n’ont pas pu être traitées.
}
w11-notif-emails-failed = Impossible de charger les adresses e-mail.
w11-encryption-loading = Chargement de l’état du chiffrement…
w11-encryption-device-title = Cet appareil
w11-encryption-device-verified = Cet appareil est vérifié.
w11-encryption-device-unverified = Cet appareil n’est pas vérifié. Vérifiez-le pour le marquer comme fiable.
w11-encryption-recovery-title = Récupération
w11-encryption-recovery-enabled = La récupération est activée. Cet appareil possède vos clés de chiffrement.
w11-encryption-recovery-disabled = La récupération est désactivée. Configurez-la pour retrouver vos clés de chiffrement si vous perdez vos appareils.
w11-encryption-recovery-incomplete = La récupération est activée, mais cet appareil ne possède pas encore vos clés de chiffrement.
w11-encryption-backup-enabled = La sauvegarde des clés est activée.
w11-encryption-backup-working = La sauvegarde des clés est en cours de configuration…
w11-encryption-backup-downloading = Téléchargement des clés depuis la sauvegarde des clés…
w11-encryption-backup-uploading = Sauvegarde des clés : { $uploaded } sur { $total }
w11-encryption-backup-disabled = La sauvegarde des clés est désactivée.
w11-encryption-set-up-recovery = Configurer la récupération
w11-encryption-turn-off = Désactiver la récupération
w11-encryption-turn-off-warning = Désactiver la récupération supprime votre stockage de clés chiffré sur le serveur. Vous ne pourrez plus récupérer vos clés depuis celui-ci.
w11-encryption-turn-off-busy = Désactivation…
w11-encryption-turn-off-failed = La récupération n’a pas pu être désactivée. Réessayez.
w11-encryption-reset-warning = Réinitialisez uniquement si vous avez perdu tous vos appareils et votre clé de récupération. La réinitialisation supprime votre sauvegarde des clés.
w11-encryption-reset = Réinitialiser l’identité cryptographique
w11-encryption-exclude-insecure = Exclure les appareils non sécurisés
w11-encryption-exclude-insecure-caption = Prend effet à la prochaine connexion ou au prochain démarrage de l’application.
w11-encryption-exclude-failed = Le paramètre n’a pas pu être enregistré. Réessayez.
w11-encryption-not-set-up = La signature croisée n’est pas encore configurée pour ce compte. Configurez la récupération pour créer vos clés de chiffrement et leur sauvegarde.
w11-encryption-exclude-loading = Chargement du paramètre…
w11-encryption-exclude-read-failed = Le paramètre n’a pas pu être lu. Ouvrez de nouveau cet onglet pour réessayer.
w11-encryption-passphrase = Phrase de passe
w11-encryption-passphrase-mismatch = Les phrases de passe ne correspondent pas.
w11-encryption-export-help = Enregistre les clés de vos messages chiffrés dans un fichier, protégé par une phrase de passe. Conservez le fichier et la phrase de passe en lieu sûr.
w11-encryption-export-failed = Les clés de salon n’ont pas pu être exportées. Réessayez.
w11-encryption-export-save-title = Enregistrer les clés de salon
w11-encryption-keys-exported = Clés exportées
w11-encryption-import-help = Charge les clés de salon depuis un fichier exporté depuis un autre client, à l’aide de sa phrase de passe.
w11-encryption-import-choose = Choisir un fichier…
w11-encryption-import-pick-title = Choisissez le fichier des clés de salon
w11-encryption-import-file = Fichier : { $file }
w11-encryption-import-failed = Les clés de salon n’ont pas pu être importées. Vérifiez la phrase de passe et réessayez.
w11-encryption-keys-imported = { $imported } clés importées sur { $total }
w11-user-settings-tab-sessions = Sessions
w11-sessions-loading = Chargement des appareils…
w11-sessions-load-failed = Impossible de charger les appareils.
w11-sessions-last-activity = Dernière activité : { $time }
w11-sessions-ip = Adresse IP : { $ip }
w11-sessions-sign-out-selected = Se déconnecter des appareils sélectionnés ({ $count })
w11-sessions-sign-out-title = Confirmer la suppression de ces appareils
w11-sessions-sign-out-explain = Saisissez le mot de passe de votre compte pour supprimer les appareils sélectionnés.
w11-sessions-sign-out-failed = Impossible de supprimer les appareils. Réessayez.
w11-sessions-manage-explain = Votre fournisseur de compte gère ces appareils.
w11-sessions-link-approval-title = Approuvez la connexion auprès de votre fournisseur de compte
w11-sessions-link-approval-body = Ouvrez la page d’approbation, approuvez la connexion là-bas, puis revenez ici.
w11-sessions-link-approval-open = Ouvrir la page d’approbation
w11-sessions-link-approved = J’ai approuvé la connexion
w11-sessions-link-done = Le nouvel appareil est connecté.
w11-sessions-link-needs-cross-signing = Configurez d’abord le chiffrement (signatures croisées) sur cet appareil
w11-sessions-link-unsupported = Ce serveur d’accueil ne permet pas de lier un appareil par code QR
w11-sessions-link-failed = Le nouvel appareil n’a pas pu être lié. Réessayez.
w11-help-version = Version de { $brand } : { $version }
w11-help-legal = Crédits
w11-help-source-code = Code source
w11-help-report-issue = Signaler un problème
w11-help-licence-link = Lire la licence complète
w11-help-licence = { $brand } est un logiciel libre distribué sous la licence publique générale GNU Affero, version 3.0.
w11-help-homeserver = Serveur d'accueil : { $url }
w11-labs-load-failed = Impossible de lire ces paramètres. Sélectionnez de nouveau l’onglet pour réessayer.
w11-labs-dehydrated-devices = Appareils déshydratés
w11-labs-dehydrated-hint = Permet à ce compte de recevoir les clés de salle lorsque tous vos appareils sont hors ligne. Prend effet à la prochaine saisie de la clé de récupération.
w11-labs-dehydrated-started = L’appareil déshydraté est configuré.
w11-labs-dehydrated-stopped = L’appareil déshydraté est supprimé.
w11-labs-dehydrated-unsupported = Ce serveur d’accueil ne le prend pas en charge.
w11-labs-dehydrated-failed = Impossible de configurer l’appareil déshydraté.
w11-user-settings-tab-desktop = Bureau
w11-desktop-group-spell = Correction orthographique
w11-desktop-autostart-unreadable = Impossible de savoir si { $brand } démarre à la connexion.
w11-desktop-autostart-failed = Impossible de modifier le démarrage de { $brand } à la connexion. Réessayez.
w11-desktop-start-minimised = Démarrer réduit
w11-desktop-tray-unavailable = Aucune zone de notification n’est disponible sur ce bureau : fermer la fenêtre quitte l’application.
w11-desktop-app-menu = Afficher { $brand } dans le menu des applications
w11-desktop-hardware-restart = Le moteur de rendu change au redémarrage de { $brand }.
w11-desktop-no-dictionaries = Aucun dictionnaire de correction orthographique n’est installé sur ce système.
w11-desktop-load-failed = Impossible de lire ces paramètres. Sélectionnez de nouveau l’onglet pour réessayer.
w11-desktop-save-failed = Impossible d’enregistrer la modification. Réessayez.
w11-desktop-group-network = Réseau
w11-desktop-proxy-label = Proxy réseau
w11-desktop-proxy-help = Adresse d’un proxy http, https ou socks5. Laissez vide pour utiliser les paramètres proxy du système.
w11-desktop-proxy-save = Enregistrer le proxy
w11-desktop-proxy-invalid = Ce n’est pas une adresse de proxy valide.
w11-desktop-proxy-scheme = Utilisez une adresse de proxy http, https, socks5 ou socks5h. { $scheme } n’est pas pris en charge.
w11-desktop-proxy-restart = Le proxy sera utilisé pour la connexion au redémarrage de { $brand }.
w11-voice-speaker = Haut-parleur
w11-voice-default = Par défaut du système
w11-voice-unavailable = Non connecté
w11-voice-load-failed = Impossible de lire ces paramètres. Sélectionnez de nouveau l’onglet pour réessayer.
w11-voice-looking = Recherche des appareils…
w11-voice-unsupported = Cette version ne peut pas lister ces appareils.
w11-voice-failed = Impossible de lister les appareils. Réessayez.
w11-voice-save-failed = Impossible d’enregistrer la modification. Réessayez.
w11-voice-refresh = Actualiser les appareils
w11-preferences-loading = Chargement des préférences…
w11-preferences-load-failed = Impossible de charger les préférences.
w11-preferences-error = Impossible d’enregistrer la modification. Réessayez.
w11-room-settings-tab-visibility = Visibilité
w11-room-settings-access-private = Privé (sur invitation uniquement)
w11-spaces-move-up = Monter
w11-spaces-move-down = Descendre

# Actions sur les messages (F15b), d’après element-web timeline|context_menu, action|forward, forward|*,
# timeline|context_menu|view_source et report_content|*.
w11-action-pin = Épingler
w11-action-unpin = Désépingler
w11-source-loading = Chargement de la source
w11-source-unavailable = Source indisponible
w11-edit-history-loading = Chargement des modifications
w11-edit-history-error = Impossible de charger l’historique des modifications
w11-edit-history-original = Original
w11-report-failed = Impossible d’envoyer le signalement
w11-report-user-title = Signaler l’utilisateur
w11-report-user-description = Signalez cet utilisateur à votre fournisseur de compte.
w11-report-user-unsupported = Votre serveur ne permet pas de signaler des utilisateurs.
w11-search-open = Rechercher des messages
w11-search-placeholder = Rechercher des messages
w11-search-close = Fermer la recherche
w11-search-scope-room = Ce salon
w11-search-scope-all = Tous les salons
w11-search-idle = Saisissez une requête et appuyez sur Entrée pour lancer la recherche.
w11-search-loading = Recherche en cours
w11-search-failed = La recherche a échoué
w11-search-no-results = Aucun message trouvé
w11-search-loading-more = Chargement de résultats supplémentaires
w11-search-load-more = Charger plus
w11-search-index-disabled = Index local désactivé : les messages chiffrés ne sont pas recherchés
w11-search-index-idle = Index local à jour
w11-search-index-crawling = Indexation de l’historique : { $done } salons sur { $total }
w11-search-index-unreadable = Index local illisible
w11-search-index-turn-on = Activer dans les paramètres

# Panneau des notifications (F18b), d’après element-web NotificationPanel.tsx.
w11-notif-loading = Chargement des notifications…
w11-notif-failed = Échec du chargement des notifications
w11-notif-row-label = { $room } — { $sender } : { $body }
w11-notif-filter-mentions = Mentions
w11-notif-empty-mentions = Vous n’avez aucune mention.
w11-space-move-failed = Impossible de déplacer l’espace
w11-space-rooms-failed = Impossible de créer { $names }

# Commandes slash (F19b) : descriptions et lignes d’usage, d’après element-web en_EN.json (slash_command).
w11-slash-part = Quitte le salon actuel
w11-slash-kick = Expulse du salon actuel l’utilisateur ayant l’identifiant donné
w11-slash-roomavatar = Change la photo du salon actuel, à partir d’une image ou d’un lien mxc://
w11-slash-help-busy = Fermez d’abord la boîte de dialogue ouverte
w11-slash-usage-plain = /plain <message>
w11-slash-usage-html = /html <message>
w11-slash-usage-rainbow = /rainbow <message>
w11-slash-usage-rainbowme = /rainbowme <action>
w11-slash-usage-spoiler = /spoiler <message>
w11-slash-usage-join = /join <#alias:server | !room:server>
w11-slash-usage-invite = /invite <@user:server> [reason]
w11-slash-usage-kick = /kick <@user:server> [reason]
w11-slash-usage-ban = /ban <@user:server> [reason]
w11-slash-usage-unban = /unban <@user:server> [reason]
w11-slash-usage-op = /op <@user:server> <power level>
w11-slash-usage-deop = /deop <@user:server>
w11-slash-usage-nick = /nick <name>
w11-slash-usage-topic = /topic <text>
w11-slash-usage-roomname = /roomname <name>
w11-slash-usage-ignore = /ignore <@user:server>
w11-slash-usage-unignore = /unignore <@user:server>
w11-slash-usage-myroomnick = /myroomnick <display_name>
w11-slash-usage-roomavatar = /roomavatar [mxc://server/id]

# Refus de la zone de rédaction pour une commande (F19b), d’après element-web slash_command.unknown_command.
w11-composer-unknown-command = Commande non reconnue : /{ $command }
w11-composer-invalid-command = Utilisation : { $usage }
w11-composer-attachment-refused = Impossible d’envoyer { $name } : { $reason }
w11-composer-attachment-refused-generic = le serveur l’a refusé
w11-composer-command-failed = Échec de la commande : { $reason }
w11-composer-command-failed-generic = la commande n’a pas pu être exécutée
w11-composer-command-forbidden = vous n’avez pas la permission nécessaire
w11-composer-command-not-found = la salle ou la personne est introuvable
w11-autocomplete-at-room = Prévenir toute la salle

# Les fichiers d’un brouillon sont conservés jusqu’à 20 Mo au total (F43b) : au-delà, seul le texte est enregistré.
w11-draft-files-too-big = Les pièces jointes de plus de 20 Mo ne sont pas conservées dans le brouillon
w11-composer-not-kept = Une modification ou des fichiers que vous n’aviez pas envoyés n’ont pas été conservés.

# Libellés accessibles des boutons à icône (F20, D27), d’après element-web en_EN.json. Les autres libellés
# réutilisent les clés qui contiennent déjà leur texte.
w11-preview-close = Fermer l’aperçu du lien
w11-preview-show-more =
    { $count ->
        [one] Afficher 1 autre aperçu
       *[other] Afficher { $count } autres aperçus
    }

# Authentification : création de compte et mot de passe oublié (F31b). Textes d’element-web lorsqu’ils existent.
w11-auth-working = En cours…
w11-auth-terms-title = Conditions d’utilisation
w11-auth-terms-intro = Acceptez les conditions pour continuer :
w11-auth-email-stage-title = Ajoutez votre adresse e-mail
w11-auth-email-verified = J’ai vérifié mon e-mail
w11-auth-resend = Le renvoyer
w11-auth-captcha-title = Résolvez le captcha
w11-auth-captcha-body = Résolvez le captcha dans votre navigateur, puis revenez ici pour continuer.
w11-auth-unsupported-title = Impossible de créer un compte ici
w11-auth-unsupported-body = Ce serveur demande une étape que cette application ne peut pas effectuer. Créez le compte sur le site du serveur à la place.
w11-auth-refused-user-in-use = Ce nom d’utilisateur est déjà pris. Essayez-en un autre.
w11-auth-refused-invalid-username = Ce nom d’utilisateur n’est pas autorisé sur ce serveur.
w11-auth-refused-weak-password = Ce mot de passe est trop faible pour ce serveur.
w11-auth-refused-exclusive = Ce nom d’utilisateur est réservé sur ce serveur.
w11-auth-refused-disabled = Les inscriptions sont fermées sur ce serveur.
w11-auth-refused-email-in-use = Cette adresse e-mail est déjà utilisée par un autre compte.
w11-auth-refused-not-confirmed = Le lien reçu par e-mail n’a pas encore été ouvert.
w11-auth-refused-other = Une erreur est survenue. Veuillez réessayer.
w11-auth-reset-intro = { $homeserver } vous enverra un lien de vérification pour réinitialiser votre mot de passe.
w11-auth-reset-sent-body = Nous avons envoyé un lien de réinitialisation à { $email }. Ouvrez-le, puis continuez ici.
w11-auth-reset-new-title = Définir un nouveau mot de passe
w11-auth-reset-new-password = Nouveau mot de passe
w11-auth-reset-logout-devices = Se déconnecter de toutes les autres sessions
w11-advanced-load-failed = Impossible de charger les détails du salon. Réessayez.
w11-advanced-upgrade-to = Passer à la version { $version }
w11-advanced-upgrade-failed = Impossible de mettre à niveau le salon. Réessayez.
w11-advanced-predecessor = Ce salon remplace un salon précédent.
w11-advanced-predecessor-link = Aller au salon précédent
w11-advanced-successor = Ce salon a été remplacé par un autre salon.
w11-advanced-successor-link = Aller au nouveau salon
w11-advanced-upgrade-title = Mettre à niveau ce salon
w11-advanced-upgrade-warning = La mise à niveau ferme ce salon et en ouvre un nouveau à la version { $version }. Les membres doivent rejoindre le nouveau salon.
w11-advanced-invite-members = Inviter les membres dans le nouveau salon
w11-roles-banned-no-reason = Aucune raison indiquée
w11-roles-unban-failed = Impossible de lever le bannissement de cet utilisateur. Réessayez.
w11-roles-banned-load-failed = Impossible de charger les utilisateurs bannis. Réessayez.
w11-room-bridges-description = Ce salon relaie les messages vers les plateformes suivantes.
w11-room-bridges-failed = Impossible de charger les passerelles.
w11-room-bridges-channel = Canal : { $channel }
w11-room-bridges-workspace = Espace de travail : { $network }
w11-room-bridges-bot = Relayé par { $bot }
w11-room-bridges-creator = Configuré par { $creator }
w11-room-acl-title = ACL du serveur
w11-room-acl-allow = Serveurs autorisés
w11-room-acl-deny = Serveurs bloqués
w11-room-acl-ip-yes = Les serveurs désignés par une adresse IP sont autorisés.
w11-room-acl-ip-no = Les serveurs désignés par une adresse IP sont bloqués.
w11-room-replaced = Ce salon a été remplacé par une mise à niveau.
w11-room-replaced-link = Aller au nouveau salon
w11-action-end-poll = Terminer le sondage
w11-poll-preview = Sondage : { $question }
w11-poll-footer-final = { $count ->
    [one] Résultat final, basé sur 1 vote
   *[other] Résultat final, basé sur { $count } votes
}
w11-poll-footer-choose = Votez pour voir les résultats. Les résultats restent masqués jusqu’à la fin du sondage.
w11-poll-footer-hidden = Les résultats restent masqués jusqu’à la fin du sondage.
w11-poll-select-many = Sélectionnez jusqu’à { $count } réponses
w11-poll-max-reached = Vous pouvez choisir jusqu’à { $count } réponses
w11-poll-winner = Gagnant
w11-poll-create-title = Créer un sondage
w11-poll-question = Question
w11-poll-missing-question = Rédigez une question.
w11-poll-option = Réponse { $number }
w11-poll-missing-option = Rédigez une réponse.
w11-poll-add-option = Ajouter une réponse
w11-poll-max-answers = Un sondage compte au plus { $count } réponses.
w11-poll-type-help = Un sondage ouvert affiche les résultats au fil des votes. Un sondage fermé ne les affiche qu’à la fin.
w11-poll-create-failed = Le sondage n’a pas pu être créé. Réessayez.
w11-poll-end-title = Terminer le sondage
w11-poll-end-body = Terminer le sondage le ferme aux nouveaux votes et affiche les résultats finaux. Cette action est irréversible.
w11-poll-end-confirm = Terminer le sondage
w11-poll-end-failed = Le sondage n’a pas pu être terminé. Réessayez.
w11-jump-last-week = La semaine dernière
w11-jump-last-month = Le mois dernier
w11-jump-beginning = Le début
w11-jump-to-date = Aller à une date…
w11-jump-dialog-title = Aller à une date
w11-jump-date-label = Date (AAAA-MM-JJ)
w11-jump-date-placeholder = AAAA-MM-JJ
w11-jump-invalid = Saisissez une date au format AAAA-MM-JJ.
w11-jump-future = La date est dans le futur.
w11-jump-no-messages = Aucun message trouvé après le { $date }
w11-jump-no-messages-room = Aucun message dans ce salon
w11-jump-failed = Impossible d’aller à cet endroit. Réessayez.
w11-jump-present = Revenir au présent
w11-jump-event-unavailable = Impossible de charger ce message. Il a peut-être été supprimé, ou vous n’y avez pas accès.
w11-jump-present-failed = Impossible de revenir aux derniers messages.

# Ligne Échap de l’onglet Clavier (F29). La formule « Fermer la boîte de dialogue ou le menu contextuel » d’Element
# n’est pas reprise : la touche ferme aussi la recherche et le formulaire de création d’espace.
w11-keyboard-close-escape = Fermer la boîte de dialogue ou la recherche

# Liens permanents d’alias (F35b) : un lien #alias:serveur ouvre le salon lorsque l’utilisateur en est membre.
w11-alias-not-found = Impossible de trouver { $alias }
w11-alias-preview-busy = Fermez la boîte de dialogue ouverte, puis ouvrez de nouveau le lien vers { $alias }

# Liens ouverts depuis une autre application, et liens vers un salon que le compte n’a pas.
w11-link-room-not-found = Impossible d’ouvrir ce lien : le salon n’existe pas ou vous n’en êtes pas membre.
w11-link-alias-unsupported = Les liens vers une adresse de salon ne peuvent pas encore être ouverts depuis une autre application : { $alias }
w11-link-user-unsupported = Les liens vers une personne ne peuvent pas encore être ouverts depuis une autre application : { $user }

# Aperçu de salon (F41a) : un lien d’alias vers un salon dont on n’est pas membre ouvre son aperçu, avec Rejoindre
# si tout le monde peut y entrer. La ligne réseau signale l’échec d’une adhésion qui n’a pas atteint le cœur.
w11-room-preview-title = Aperçu du salon
w11-room-preview-cannot-join = Vous avez besoin d’une invitation pour rejoindre ce salon.
w11-room-preview-knock-only = Ce salon n’accepte que les demandes d’adhésion, que Lattice ne peut pas encore envoyer
w11-room-preview-join-failed = Impossible de rejoindre ce salon. Réessayez.
w11-room-preview-network-failed = Impossible de joindre le serveur. Réessayez.

# Suggestions orthographiques (F39b) : la fenêtre d’un mot mal orthographié dans la zone de rédaction.
w11-spell-no-suggestions = Aucune suggestion

# Résumé de création de salon (D3a), d’après created_and_configured_the_room d’element-web : les événements
# du créateur d’un nouveau salon regroupés en une seule ligne.
w11-banner-later = Plus tard
w11-reset-confirm-devices = Tous les appareils sur lesquels vous êtes connecté devront être confirmés à nouveau
w11-reset-confirm-action = Réinitialiser l'identité
w11-banner-verify-description =Bientôt, les appareils non vérifiés ne pourront plus envoyer ni recevoir de messages.
w11-create-room-failed = Impossible de créer le salon. Réessayez.
w11-create-room-hint-name = Saisissez un nom pour le salon.
w11-create-room-hint-address = Saisissez une adresse pour le salon public.

# Boîte de dialogue Démarrer une conversation (F44b), d’après InviteDialog d’element-web. Element n’a pas de chaîne
# en_EN pour le libellé de recherche, le bouton Aller ni la ligne d’échec : nouvelles clés.
w11-start-dm-title = Démarrer une conversation
w11-start-dm-search = Rechercher des personnes
w11-start-dm-placeholder = Nom ou identifiant Matrix
w11-start-dm-opening = Ouverture…
w11-start-dm-failed = Impossible de démarrer la conversation. Réessayez.
w11-start-dm-search-failed = Impossible de rechercher. Réessayez.
w11-start-dm-check-failed = Impossible de vérifier les comptes. Réessayez.
w11-start-dm-hint = Choisissez une personne dans les résultats.

# Boîte de dialogue d’invitation (F50) : la boîte Démarrer une conversation en mode invitation, d’après InviteDialog
# d’element-web. La ligne d’invitation et le message éphémère n’ont pas de chaîne element-web : nouvelles clés.
w11-invite-in-room = Dans le salon
w11-invite-unpick = Retirer { $name }
w11-invite-failed = Impossible d’inviter { $users }. Réessayez.
w11-invite-hint = Choisissez les personnes à inviter.
w11-invite-checking = Vérification de l’existence du compte…
w11-invite-unknown = { $users } pourrait ne pas exister
w11-invite-unknown-title = Compte inconnu
w11-invite-anyway = Inviter quand même
w11-invite-done = { $count ->
    [one] 1 personne invitée.
   *[other] { $count } personnes invitées.
}

# Vérifier un utilisateur (F50) : depuis le panneau de droite, la vérification d’un seul utilisateur (vérification
# d’utilisateur d’element-web). Les lignes d’attente et de fin nomment l’utilisateur.
w11-verify-user-title = Vérifier { $user }
w11-verify-user-done = Vous avez vérifié { $user }.
w11-verify-waiting-device = En attente de l’acceptation sur { $device }…

# Boîte de dialogue Explorer les salons (F44c), d’après l’annuaire public de salons d’element-web (SpotlightDialog).
# Element fournit le titre (« Explorer les salons »), « Rejoindre », « Voir », « Adhésion… », « Aucun résultat » et
# « Charger plus » ; le libellé de recherche, son texte indicatif et la ligne d’échec sont de nouvelles clés.
w11-explore-rooms-placeholder = Nom ou adresse
w11-explore-rooms-load-more = Charger plus
w11-explore-rooms-join-failed = Impossible de rejoindre ce salon. Réessayez.
w11-explore-rooms-search-failed = Impossible de rechercher. Réessayez.
w11-user-menu = Menu utilisateur
w11-lightbox-fit = Ajuster
w11-lightbox-rotate-left = Pivoter à gauche
w11-lightbox-rotate-right = Pivoter à droite
w11-lightbox-failed = Cette image n’a pas pu être chargée.

## Lieux (F53)
w11-location-open-map = Ouvrir dans la carte
w11-location-place = Lieu
w11-location-place-help = « lat, lon », un lien geo: ou un lien OpenStreetMap ou Google Maps.
w11-location-description = Description (facultative)
w11-location-invalid = Ce n’est pas un lieu. Utilisez « lat, lon », un lien geo: ou un lien de carte.
w11-location-share-failed = Le lieu n’a pas pu être partagé. Réessayez.
w11-location-no-map = Aucune carte n’est configurée : il n’y a pas de carte où choisir un lieu. Saisissez les coordonnées ou collez un lien de carte.
w11-location-pick-drop = Sélectionner un lieu
w11-location-pick-move = Sélectionner un nouveau lieu
w11-share-room-title = Partager le salon
w11-share-room-copied = Copié
w11-copied = Copié
w11-share-room-creating = Création du lien…
w11-panel-share-room = Partager le salon
w11-panel-export-chat = Exporter la conversation
w11-export-range-last = Derniers messages
w11-export-size-limit = Taille maximale (Mo)
w11-export-progress = Export en cours… { $count ->
    [one] 1 événement
   *[other] { $count } événements
}
w11-export-done = Conversation exportée
w11-export-done-skipped = Conversation exportée ({ $count ->
    [one] 1 pièce jointe ignorée
   *[other] { $count } pièces jointes ignorées
})
w11-export-failed = La conversation n’a pas pu être exportée. Réessayez.
w11-export-error-network = La conversation n’a pas pu être exportée : le serveur est injoignable.
w11-room-list-menu-copy-link = Copier le lien du salon
w11-keyboard-key-digits = 0-9
w11-keyboard-action-toggle-user-menu = Menu du compte
w11-keyboard-action-toggle-room-side-panel = Afficher ou masquer le panneau d’informations du salon
w11-keyboard-action-show-keyboard-settings = Afficher les raccourcis clavier
w11-keyboard-action-go-to-home = Aller à l’accueil
w11-keyboard-action-filter-rooms = Sélecteur rapide
w11-keyboard-action-next-unread-room = Salon suivant avec des messages non lus
w11-keyboard-action-prev-unread-room = Salon précédent avec des messages non lus
w11-keyboard-action-next-room = Salon suivant
w11-keyboard-action-prev-room = Salon précédent
w11-keyboard-action-previous-visited = Salon ou espace visité précédent
w11-keyboard-action-next-visited = Salon ou espace visité suivant
w11-keyboard-action-next-landmark = Repère suivant
w11-keyboard-action-previous-landmark = Repère précédent
w11-keyboard-action-search-in-room = Rechercher dans le salon
w11-keyboard-action-dismiss-read-marker = Masquer le marqueur de lecture
w11-keyboard-action-jump-latest-message = Aller au dernier message
w11-keyboard-action-select-room = Ouvrir le salon sélectionné
w11-keyboard-action-room-list-down = Salon suivant dans la liste
w11-keyboard-action-room-list-up = Salon précédent dans la liste
w11-keyboard-action-format-code = Code en ligne
w11-keyboard-action-undo = Annuler
w11-keyboard-action-redo = Rétablir
w11-keyboard-action-cursor-start = Placer le curseur au début
w11-keyboard-action-cursor-end = Placer le curseur à la fin
w11-keyboard-action-cancel-reply-or-edit = Annuler la réponse ou la modification
w11-keyboard-action-edit-next = Modifier le message suivant
w11-keyboard-action-edit-prev = Modifier le message précédent
w11-keyboard-action-history-next = Message suivant dans l’historique
w11-keyboard-action-history-prev = Message précédent dans l’historique
w11-keyboard-action-toggle-mic = Activer ou désactiver le micro pendant un appel
w11-keyboard-action-toggle-webcam = Activer ou désactiver la caméra pendant un appel
w11-keyboard-action-arrow-left = Flèche gauche
w11-keyboard-action-arrow-up = Flèche haut
w11-keyboard-action-arrow-right = Flèche droite
w11-keyboard-action-arrow-down = Flèche bas
w11-keyboard-action-comma = Virgule
w11-keyboard-action-cancel-autocomplete = Fermer la saisie semi-automatique
w11-keyboard-action-next-suggestion = Suggestion suivante
w11-keyboard-action-previous-suggestion = Suggestion précédente
w11-custom-emoji = Émoji personnalisé
w11-receipts-seen-by = Vu par { $users }
w11-composer-edit-attachments = Retirez les fichiers joints pour modifier ce message.
w11-composer-save = Enregistrer
w11-actions-react = Réagir
w11-actions-remove-reason = Motif (facultatif)
w11-actions-quote = Citer
w11-reaction-picker-title = Ajouter une réaction
w11-devtools-send-account-data = Envoyer des données de compte
w11-devtools-state-empty = Ce salon n’a aucun événement d’état.
w11-devtools-account-empty = Aucune donnée de compte n’est définie.
w11-devtools-empty-key = (vide)
w11-devtools-event-type = Type d’événement
w11-devtools-type-placeholder = Par exemple m.room.topic
w11-devtools-state-key = Clé d’état
w11-devtools-form-state-event = Événement d’état
w11-devtools-event-content = Contenu (JSON)
w11-devtools-lookup = Rechercher
w11-devtools-lookup-absent = Aucune donnée de compte de ce type
w11-devtools-error-network = Impossible de joindre le serveur.
w11-devtools-error-auth = Vous n’êtes pas connecté.
w11-devtools-error-forbidden = Vous n’êtes pas autorisé à faire cela.
w11-devtools-error-not-found = Introuvable.
w11-devtools-error-rate-limited = Trop de requêtes, réessayez plus tard.
w11-devtools-error-crypto = Erreur de chiffrement.
w11-devtools-title = Outils de développement
w11-devtools-room-id = ID du salon : { $id }
w11-devtools-type-count = { $event_type } ({ $count })
w11-devtools-back = Retour
w11-devtools-edit = Modifier
w11-devtools-explore-room-state = Explorer l’état du salon
w11-devtools-explore-account-data = Explorer les données de compte
w11-devtools-send-timeline-event = Envoyer un événement personnalisé de la chronologie
w11-devtools-send-state-event = Envoyer un événement d’état personnalisé
w11-devtools-send = Envoyer
w11-devtools-event-sent = Événement envoyé !
w11-devtools-event-id = ID de l’événement : { $id }
w11-devtools-saved = Enregistré
w11-devtools-loading = Chargement…
w11-devtools-json-label = JSON
w11-user-menu-feedback = Commentaires
w11-feedback-title = Commentaires
w11-feedback-description = Signalez un bug ou proposez une amélioration sur le gestionnaire de tickets de Lattice.
w11-feedback-open-tracker = Ouvrir le gestionnaire de tickets
w11-feedback-debug-logs = Envoyer les journaux de débogage
w11-feedback-debug-logs-hint = Les journaux de débogage nous aident à trouver la cause d'un problème. Vous pouvez ajouter une note lors de l'envoi.
w11-pinned-row-label = Ouvrir le message épinglé de { $sender } : { $body }
w11-user-menu-sign-out = Se déconnecter
w11-sign-out-title = Se déconnecter
w11-sign-out-confirm = Voulez-vous vraiment vous déconnecter ?
w11-sign-out-no-backup = La sauvegarde des clés n’est pas configurée. Si vous vous déconnectez, les messages chiffrés de cet appareil seront perdus, et vous ne pourrez plus les lire.
w11-sign-out-set-up-backup = Configurer la sauvegarde des clés
w11-sign-out-anyway = Je ne veux pas de mes messages chiffrés
w11-sign-out-cancel = Annuler
w11-sign-out-action = Se déconnecter
w11-sign-out-busy = Déconnexion en cours…
w11-sign-out-error = Impossible de se déconnecter. Réessayez.
w11-sign-out-error-network = Impossible de joindre le serveur. Réessayez.

# Éditeur de texte enrichi (F66b) : bouton de mode et barre de mise en forme riche.
w11-composer-rich-mode-toggle = Éditeur de texte enrichi
w11-composer-format-remove-links = Supprimer les liens

# Connexion par code QR (F67b) : chaînes absentes d'Element.
w11-auth-qr-code-label = Code QR à scanner avec un autre appareil
w11-auth-qr-starting = Démarrage…
w11-auth-qr-syncing = Configuration du chiffrement…
w11-auth-qr-unsupported = Ce serveur ne prend pas en charge la connexion par code QR
w11-auth-qr-wrong-code = Le code ne correspond pas
w11-room-list-filters-show = Afficher tous les filtres
w11-room-list-filters-hide = Afficher moins de filtres
# Clé de récupération acceptée, mais cette session n'est pas encore vérifiée (stockage des clés désynchronisé).
w11-recovery-unverified = Votre clé de récupération a déverrouillé l'historique de vos messages, mais cette session n'a pas pu être vérifiée : le stockage des clés n'est pas synchronisé avec l'identité actuelle de votre compte.
w11-recovery-unverified-reset = Réinitialiser l'identité
w11-recovery-restoring = Restauration des clés depuis la sauvegarde
# --- task A ---
w11-account-phone-remove-failed = Impossible de supprimer ce numéro de téléphone. Réessayez.
w11-auth-sign-in-hint-both = Saisissez un nom d'utilisateur et un mot de passe pour vous connecter.
w11-auth-sign-in-hint-username = Saisissez un nom d'utilisateur pour vous connecter.
w11-auth-sign-in-hint-password = Saisissez un mot de passe pour vous connecter.
# --- task C ---
w11-slash-confetti = Envoie le message donné avec des confettis
w11-slash-fireworks = Envoie le message donné avec des feux d’artifice
w11-slash-rainfall = Envoie le message donné avec une pluie
w11-slash-snowfall = Envoie le message donné avec de la neige
w11-slash-spaceinvaders = Envoie le message donné avec un effet à thème spatial
w11-slash-hearts = Envoie le message donné avec des cœurs
# --- task B ---
w11-panel-copy-user-id = Copier l'identifiant utilisateur
w11-sessions-verify = Vérifier
w11-search-quick-heading = Messages
w11-search-quick-messages = Rechercher des messages pour « { $query } »
w11-search-quick-searching = Recherche en cours…
# Session terminée par le serveur : affiché sur le formulaire de connexion.
w11-auth-signed-out = Vous avez été déconnecté. Reconnectez-vous pour continuer.
w11-auth-soft-logout-intro-sso = Connectez-vous pour retrouver l'accès à votre compte.
w11-spaces-add-title = Ajouter des salons existants
w11-spaces-add-dms = Messages directs
w11-spaces-create-name-required = Saisissez un nom pour l’espace.
w11-create-room-alias-invalid = Utilisez uniquement des lettres minuscules, des chiffres et . _ - = /

w11-explore-rooms-title = Explorer les salons
w11-explore-rooms-title-spaces = Explorer les espaces

w11-action-copy-image = Copier l’image
w11-action-save-image = Enregistrer l’image
w11-image-copy-failed = Impossible de copier l’image. Réessayez.

## Messages longs découpés
w11-settings-split-long-messages = Découper les messages longs
w11-feature-split-long-messages = Découper les messages longs
w11-feature-split-long-messages-description = Envoie un message long en plusieurs messages sous la longueur choisie, en coupant aux paragraphes, aux phrases ou entre les mots, sans couper les blocs de code.
w11-split-intro = Quand un message dépasse la limite, il est envoyé en plusieurs messages dans l’ordre. La coupure se fait après un paragraphe, sinon après une phrase ou un saut de ligne, sinon entre deux mots.
w11-split-off = Activez la fonctionnalité Découper les messages longs pour modifier ces réglages.
w11-split-loading = Chargement des réglages…
w11-split-failed = Impossible de charger les réglages.
w11-split-max-chars = Nombre maximal de caractères par message
w11-split-preset-default = Par défaut ({ $chars })
w11-split-preset-discord = Discord ({ $chars })
w11-split-preset-irc = IRC ({ $chars })
w11-split-irc-hint = IRC limite les messages à environ 400 octets ; les caractères hors ASCII prennent plus d’un octet.
w11-split-keep-formatting = Conserver la mise en forme
w11-split-keep-formatting-hint = Le Markdown et les blocs de code restent mis en forme ; chaque partie est rendue séparément.
w11-split-show-counter = Ajouter un compteur de parties comme (1/3) à chaque message
w11-split-save = Enregistrer
w11-split-invalid = Saisissez un nombre entier entre 100 et 10000 caractères.
w11-split-save-failed = Impossible d’enregistrer les réglages. Réessayez.
w11-split-edit-hint = Cette modification dépasse la limite de découpage. Les modifications ne sont pas découpées en plusieurs messages.
w11-split-in-progress = Attendez l’envoi des parties du message précédent.
w11-split-send-failed = Impossible d’envoyer toutes les parties du message. Le texte non envoyé est revenu dans le compositeur.
w11-composer-text-refused = Impossible d’envoyer le message. Son texte est revenu dans le compositeur.
w11-composer-edit-refused = Impossible d’enregistrer la modification. Son texte est revenu dans le compositeur, comme nouveau message.
w11-unsent-text = Impossible d’envoyer un message dans { $room }. Son texte est revenu dans le brouillon de ce salon.
w11-unsent-account = { $account } : { $notice }
w11-split-html-hint = Les messages en texte enrichi et HTML sont découpés en parties en texte simple, pour ne couper aucune balise.

## Commandes personnalisées
w11-settings-custom-commands = Commandes personnalisées
w11-feature-custom-commands = Commandes personnalisées
w11-feature-custom-commands-description = Vos propres /commandes et alias qui s’étendent dans le compositeur, avec {"{args}"}, {"{room}"}, {"{me}"} et {"{date}"}.
w11-custom-commands-intro = Chaque commande personnalisée commence par une barre oblique dans le compositeur. Variables : {"{args}"}, {"{room}"}, {"{me}"} et {"{date}"}.
w11-custom-commands-off = Activez la fonctionnalité Commandes personnalisées pour modifier les commandes. Les commandes sont conservées tant qu’elle est désactivée, mais ne sont pas étendues.
w11-custom-commands-loading = Chargement des commandes…
w11-custom-commands-failed = Impossible de charger les commandes personnalisées.
w11-custom-commands-action-failed = Impossible d’enregistrer la modification. Les commandes sont affichées telles qu’enregistrées.
w11-custom-commands-none = Aucune commande personnalisée pour le moment.
w11-custom-commands-send-immediately = Envoie immédiatement
w11-custom-commands-insert = Insère dans le compositeur
w11-custom-commands-up = Monter
w11-custom-commands-down = Descendre
w11-custom-commands-edit = Modifier
w11-custom-commands-delete = Supprimer
w11-custom-commands-form-title = Ajouter ou modifier une commande
w11-custom-commands-name = Nom de la commande (sans /)
w11-custom-commands-expansion = Expansion
w11-custom-commands-placeholders = Variables : {"{args}"} arguments, {"{room}"} identifiant du salon, {"{me}"} votre identifiant, {"{date}"} date du jour.
w11-custom-commands-builtin-clash = Ce nom est celui d’une commande intégrée. Les commandes intégrées gagnent : choisissez un autre nom.
w11-custom-commands-duplicate = Une autre commande personnalisée utilise déjà ce nom.
w11-custom-commands-add = Ajouter
w11-custom-commands-update = Enregistrer
w11-custom-commands-cancel = Annuler
w11-custom-commands-limits = Un nom fait au plus { $name_chars } caractères, une expansion au plus { $expansion_chars }, et la liste garde au plus { $count } commandes.
w11-custom-commands-import-export-title = Importer / exporter (JSON)
w11-custom-commands-import-json = Collez le JSON ici
w11-custom-commands-import = Importer
w11-custom-commands-export = Copier le JSON
w11-custom-commands-import-invalid = Ce n’est pas une liste JSON de commandes personnalisées.
w11-custom-commands-import-too-large = Le JSON dépasse 512 Ko.
w11-custom-commands-import-empty = Collez d’abord du JSON.
w11-custom-commands-exported = Le JSON a été copié dans le presse-papiers.
w11-custom-commands-import-failed = Impossible d’importer les commandes. Vérifiez leurs noms et les limites.
w11-custom-commands-tag = personnalisée
w11-lock-shortcut = Verrouiller l’application
w11-lock-tray-toggle = Afficher/Masquer
w11-lock-tray-lock = Verrouiller
w11-lock-tray-quit = Quitter
w11-lock-title = { $app } est verrouillé
w11-lock-passcode = Code
w11-lock-unlock = Déverrouiller
w11-lock-unlocking = Vérification…
w11-lock-wrong = Code incorrect. Réessayez.
w11-lock-wait = Trop de codes incorrects. Réessayez dans { $time }.
w11-lock-keyring-failed = Le trousseau du système n’a pas répondu : le code ne peut pas être vérifié. Déverrouillez votre trousseau, puis réessayez.
w11-lock-call = Appel entrant. Déverrouillez pour répondre.
w11-lock-call-silence = Couper le son
w11-lock-call-active = Appel en cours. Microphone allumé.
w11-lock-call-muted = Appel en cours. Microphone coupé.
w11-lock-call-connecting = Connexion à un appel. Le microphone sera allumé.
w11-lock-call-connecting-muted = Connexion à un appel. Le microphone sera coupé.
w11-lock-call-mute = Couper le micro
w11-lock-call-hang-up = Raccrocher
w11-voice-recording-stopped = Enregistrement arrêté
w11-lock-recording-kept = Votre enregistrement vocal s’est arrêté au verrouillage de l’application. Vous pouvez encore l’envoyer.
w11-lock-recording-lost = Votre enregistrement vocal s’est arrêté au verrouillage de l’application et n’a pas pu être conservé.
w11-lock-checking-title = Lecture du verrouillage…
w11-lock-keyring-title = Impossible d’ouvrir votre trousseau
w11-lock-keyring = Votre code est vérifié avec le trousseau du système, qui est illisible pour le moment. Déverrouillez votre trousseau, puis réessayez. Rien n’a été supprimé.
w11-lock-retry = Réessayer
w11-lock-damaged-title = Le code ne peut pas être vérifié
w11-lock-damaged = Un code a été défini, mais ce qui sert à le vérifier manque dans le trousseau du système ou est endommagé. Pour réutiliser l’application, déconnectez tous les comptes de cet appareil.
w11-lock-forgot = Code oublié ?
w11-lock-forgot-title = Déconnecter tous les comptes ?
w11-lock-forgot-continue = Déconnecter tous les comptes…
w11-lock-forgot-explain = Le code ne peut pas être récupéré. Le seul moyen de l’enlever est de déconnecter tous les comptes de cet appareil. Vous pourrez ensuite vous reconnecter avec le mot de passe de votre compte.
w11-lock-forgot-keys = Les messages chiffrés ne pourront plus être lus, sauf si la sauvegarde des clés est active et que vous avez votre clé de récupération, ou si vous êtes connecté sur un autre appareil.
w11-lock-forgot-local = Ce qui n’est enregistré que sur cet appareil est supprimé définitivement : brouillons, messages programmés, rappels, messages enregistrés, dossiers, thèmes et autres réglages des fonctions supplémentaires.
w11-lock-erase = Déconnecter et supprimer
w11-lock-erase-failed = Impossible de commencer. Rien n’a été supprimé. Réessayez.
w11-lock-cancel = Annuler
w11-lock-erasing-title = Déconnexion…
w11-lock-erasing = L’application redémarre ensuite.
w11-lock-settings-title = Verrouillage de l’application
w11-lock-settings-explain = Demander un code avant d’afficher quoi que ce soit, pour tous les comptes de cet appareil. C’est un écran de confidentialité : il empêche les personnes qui passent de lire vos messages. Il ne chiffre pas vos fichiers et n’arrête donc pas quelqu’un qui peut utiliser votre session d’ordinateur ou copier vos fichiers.
w11-lock-settings-unsupported = Le verrouillage n’est pas disponible ici.
w11-lock-settings-set = Définir un code
w11-lock-settings-change = Changer le code
w11-lock-settings-off = Désactiver
w11-lock-settings-now = Verrouiller maintenant ({ $keys })
w11-lock-settings-current = Code actuel
w11-lock-settings-new = Nouveau code
w11-lock-settings-repeat = Répéter le nouveau code
w11-lock-settings-hint = Au moins { $count } caractères. Les lettres et les symboles sont acceptés, et plus c’est long, plus c’est sûr. Si vous l’oubliez, vous devrez déconnecter tous les comptes.
w11-lock-settings-too-short = Utilisez au moins { $count } caractères.
w11-lock-settings-mismatch = Les deux codes sont différents.
w11-lock-settings-save = Enregistrer
w11-lock-settings-confirm-off = Désactiver le verrouillage
w11-lock-settings-cancel = Annuler
w11-lock-settings-failed = Le trousseau du système est inutilisable : rien n’a été modifié. Déverrouillez votre trousseau, puis réessayez.
w11-lock-settings-idle = Verrouiller en mon absence
w11-lock-settings-idle-minutes = Après { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
}
w11-lock-settings-idle-hour = Après 1 heure
w11-lock-settings-idle-never = Jamais
w11-lock-settings-idle-help = Temps sans utiliser le clavier ni la souris dans l’application, y compris pendant la veille de l’ordinateur. L’application ne se verrouille jamais d’elle-même pendant un appel ou un enregistrement vocal.
w11-lock-settings-hide = Verrouiller quand la fenêtre est masquée dans la zone de notification
w11-lock-settings-minimise = Verrouiller quand la fenêtre est réduite
w11-lock-settings-minimise-help = Certains environnements Linux ne signalent pas aux applications qu’elles sont réduites. Dans ce cas, utilisez le délai ci-dessus.
w11-lock-settings-start = Verrouiller au démarrage
w11-lock-settings-start-help = Si l’application était verrouillée à sa fermeture, elle démarre toujours verrouillée.
w11-lock-settings-notifications = Masquer les noms et les messages dans les notifications quand l’application est verrouillée
