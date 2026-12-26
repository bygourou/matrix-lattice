# Translate messages
mod-translate = Traduction des messages
mod-translate-description = Traduisez les messages et vos brouillons avec le service de traduction de votre choix. Le texte est envoyé à ce service, et seulement quand vous cliquez sur « Traduire ».
mod-translate-entry = Traduire
mod-translate-composer = Traduire le brouillon

## Under a message
mod-translate-loading = Traduction en cours…
mod-translate-credit = Traduit par { $host }
mod-translate-credit-from = Traduit par { $host } (original : { $language })
mod-translate-same = { $host } a renvoyé le même texte : il est peut-être déjà dans votre langue.
mod-translate-show-original = Afficher l’original
mod-translate-cancel = Annuler
mod-translate-dismiss = Fermer
mod-translate-retry = Réessayer
mod-translate-open-settings = Ouvrir les paramètres
mod-translate-waiting = Rien n’a été envoyé. Acceptez d’abord l’envoi du texte à { $host }.
mod-translate-review = Voir la demande

## The dialog that asks for the consent
mod-translate-consent-title = Envoyer du texte à { $host } ?
mod-translate-consent-plain = Le texte que vous traduisez sera envoyé à { $host }, qui pourra le lire. Rien n’a encore été envoyé.
mod-translate-consent-encrypted = Ce texte vient d’un salon chiffré. Pour le traduire, le texte déchiffré sera envoyé à { $host }, qui pourra le lire. Rien n’a encore été envoyé.
mod-translate-consent-once = Si vous acceptez, la question ne sera plus posée pour ce serveur. Le texte n’est toujours envoyé que quand vous cliquez sur « Traduire ».
mod-translate-consent-once-plain = Si vous acceptez, la question ne sera reposée pour ce serveur que la première fois dans un salon chiffré. Le texte n’est toujours envoyé que quand vous cliquez sur « Traduire ».
mod-translate-consent-agree = Envoyer et traduire

## The dialog of the draft
mod-translate-draft-title = Traduire le brouillon
mod-translate-draft-original = Votre brouillon
mod-translate-draft-replace = Remplacer mon brouillon
mod-translate-draft-note = Les mentions et la mise en forme deviennent du texte simple. Votre brouillon est seulement remplacé, il n’est pas envoyé.
mod-translate-draft-changed = Votre brouillon a changé entre-temps : il n’a pas été remplacé.

## Settings
mod-translate-settings-loading = Chargement…
mod-translate-load-failed = Impossible de charger les paramètres de traduction.
mod-translate-save-failed = Impossible d’enregistrer la modification. Réessayez.
mod-translate-service = Service de traduction
mod-translate-provider-libretranslate = LibreTranslate
mod-translate-provider-deepl = DeepL
mod-translate-provider-openai = Modèle de langage (compatible OpenAI, Ollama, llama.cpp)
mod-translate-deepl-help = Votre clé DeepL indique si le serveur gratuit ou payant de DeepL est utilisé.
mod-translate-address = Adresse du serveur
mod-translate-address-help = Commence par https://. Un serveur sur cet ordinateur ou sur votre réseau local peut utiliser http://.
mod-translate-address-help-openai = L’adresse avant /chat/completions. Commence par https://, ou http:// pour un serveur sur cet ordinateur ou sur votre réseau local.
mod-translate-model = Modèle
mod-translate-model-placeholder = Le nom du modèle sur le serveur
mod-translate-key = Clé d’API
mod-translate-key-optional = Clé d’API (si le serveur en demande une)
mod-translate-key-stored = Une clé est enregistrée
mod-translate-key-help = Conservée dans le trousseau de cet ordinateur. Changer de serveur supprime la clé enregistrée.
mod-translate-save = Enregistrer
mod-translate-saved = Enregistré.
mod-translate-remove-key = Supprimer la clé
mod-translate-forget = Supprimer ce service
mod-translate-languages = Langues
mod-translate-language-placeholder = Choisir une langue
mod-translate-target = Traduire les messages en
mod-translate-target-app = Langue de l’application ({ $language })
mod-translate-draft-target = Traduire les brouillons en
mod-translate-places = Où l’afficher
mod-translate-place-menu = Dans le menu d’un message
mod-translate-place-composer = Bouton dans la zone de rédaction

## Errors
mod-translate-error-not-configured = Aucun service de traduction n’est encore configuré.
mod-translate-error-invalid-address = Saisissez une adresse complète, comme https://translate.example.org.
mod-translate-error-insecure-address = Ce serveur n’est pas sur votre réseau local : son adresse doit commencer par https://.
mod-translate-error-missing-model = Saisissez le nom du modèle.
mod-translate-error-missing-key = Ce service demande une clé d’API.
mod-translate-error-invalid-key = Ceci ne ressemble pas à une clé d’API : elle contient des espaces ou des caractères inhabituels.
mod-translate-error-bad-key = Le service a refusé la clé d’API, ou en demande une.
mod-translate-error-quota = Votre quota auprès du service de traduction est épuisé.
mod-translate-error-rate-limited = Trop de demandes. Patientez un instant, puis réessayez.
mod-translate-error-too-long = Ce texte est trop long pour être traduit ({ $max } caractères au maximum, ou moins selon le service).
mod-translate-error-nothing = Il n’y a pas de texte à traduire ici.
mod-translate-error-language = Le service ne sait pas traduire cette langue.
mod-translate-error-unreachable = Impossible de joindre le service de traduction.
mod-translate-error-timeout = Le service de traduction a mis trop de temps à répondre.
mod-translate-error-wrong-address = Le service ne connaît pas cette adresse ou ce modèle. Vérifiez-les dans les paramètres.
mod-translate-error-server = Le service de traduction a rencontré un problème.
mod-translate-error-answer = Le service de traduction a renvoyé une réponse qui n’est pas une traduction.
mod-translate-error-other = Une erreur est survenue. Réessayez.
