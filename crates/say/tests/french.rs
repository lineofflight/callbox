//! French through Pocket's `estelle`, heard back by listen's Parakeet v3.

mod common;

use common::{Held, assert_held, round_trip};
use say::language::Language;
use say::tts::numbers::french::read_numbers;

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

/// The rates first measured through Core ML, and through ONNX on Linux,
/// the mean of two runs each, its digits read as words first (see
/// `tts::pocket::text`). Missed on both: veux-tu, and the silent letters
/// of ils prennent.
const MAIN: Held = Held {
    coreml: 0.025,
    onnx: 0.025,
};
const HARD_NOW: Held = Held {
    coreml: 0.030555555555555555,
    onnx: 0.024305555555555556,
};

#[test]
#[ignore = "needs the Pocket packs and listen's model"]
fn french_round_trips_no_worse_than_measured() {
    let main = round_trip(Language::French, "fr", &SENTENCES, read_numbers);
    let hard = round_trip(Language::French, "fr_hard", &HARD, read_numbers);
    assert_held(Language::French, main, MAIN);
    assert_held(Language::French, hard, HARD_NOW);
}
