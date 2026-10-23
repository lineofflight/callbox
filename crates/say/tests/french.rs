//! French through Charsiu and Kokoro's `ff_siwis`, heard back by Whisper
//! set to French.

mod common;

use common::{Held, assert_no_worse, round_trip};
use say::language::Language;
use say::tts::french::read_numbers;

const SENTENCES: [&str; 5] = [
    "C'est fait, j'ai corrigé le test et envoyé la modification sur la branche principale.",
    "J'ai relu le code et trouvé une erreur dans la fonction qui calcule les impôts.",
    "Les tests passent maintenant, mais le déploiement prend plus de temps que d'habitude.",
    "Veux-tu que je mette à jour les dépendances avant d'ouvrir la demande de fusion ?",
    "Je n'ai pas pu me connecter à la base de données, alors je vais réessayer dans une minute.",
];

/// Numbers, tech words, and silent letters: hier, ils prennent, œil.
const HARD: [&str; 5] = [
    "Il y a 3 tests en échec dans le module de paiement ; je les corrige tout de suite.",
    "J'ai exécuté la commande et le conteneur Docker a redémarré sans problème.",
    "L'appel à l'API renvoie un JSON vide quand l'utilisateur n'a pas les droits.",
    "Les journaux montrent que 42 requêtes ont échoué depuis hier soir.",
    "Aujourd'hui, ils prennent en compte les deux nouveaux paramètres ; jette un œil quand tu peux.",
];

/// The rates measured with French's mapping, against espeak's 0% and
/// 1.2%. One word missed in the fourth sentence's 16: mette, heard as
/// its homophone mets; none through Core ML.
const MAIN: Held = Held {
    onnx: 1.0 / 16.0 / 5.0,
    coreml: 0.0,
};
const HARD_NOW: Held = Held::same(0.0);

#[test]
#[ignore = "needs the Kokoro and Whisper models and the ff_siwis voice"]
fn french_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::French, "fr", &SENTENCES, read_numbers);
    let hard = round_trip(Language::French, "fr_hard", &HARD, read_numbers);
    assert_no_worse(main, MAIN);
    assert_no_worse(hard, HARD_NOW);
}
