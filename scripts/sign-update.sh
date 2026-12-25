#!/bin/sh
# Print the EdDSA signature Sparkle checks an update by, for a file, once
# it is seen to match SUPublicEDKey in macos/Info.plist: signed with any
# other key, every Woofer.app out there would refuse the update.
#   scripts/sign-update.sh <file> [Info.plist]
#
# The private key is SPARKLE_EDDSA_KEY, else the one Sparkle's
# generate_keys put in the login keychain, which may ask to be read.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
file=$1
plist=${2:-$root/macos/Info.plist}
public=$(plutil -extract SUPublicEDKey raw "$plist")
if [ -z "$public" ]; then
	echo "sign-update: SUPublicEDKey is empty in $plist; see Releasing in AGENTS.md" >&2
	exit 1
fi
sign_update="$root/macos/menubar/.build/artifacts/sparkle/Sparkle/bin/sign_update"
if [ ! -x "$sign_update" ]; then
	swift package --package-path "$root/macos/menubar" resolve >&2
fi
if [ -n "${SPARKLE_EDDSA_KEY:-}" ]; then
	signature=$(printf '%s\n' "$SPARKLE_EDDSA_KEY" | "$sign_update" --ed-key-file - -p "$file")
else
	signature=$("$sign_update" -p "$file")
fi
swift - "$public" "$signature" "$file" <<'EOT'
import CryptoKit
import Foundation
let arguments = CommandLine.arguments.suffix(3).map { $0 }
guard let key = Data(base64Encoded: arguments[0]).flatMap({ try? Curve25519.Signing.PublicKey(rawRepresentation: $0) }),
      let signature = Data(base64Encoded: arguments[1]),
      key.isValidSignature(signature, for: try Data(contentsOf: URL(fileURLWithPath: arguments[2])))
else {
    FileHandle.standardError.write(Data("sign-update: the private key is not SUPublicEDKey's\n".utf8))
    exit(1)
}
EOT
echo "$signature"
