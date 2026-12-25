#!/bin/sh
# Print the appcast for a release: the one item Sparkle reads, from the
# latest GitHub release, to offer it to an older Woofer.app. Each release
# carries its own, so it lists that release alone.
#   scripts/appcast.sh <version> <zip> <signature> <notes.md>
#
# <signature> is what scripts/sign-update.sh prints for <zip>.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
version=$1
zip=$2
signature=$3
notes=$4
project=https://github.com/lineofflight/woofer
cat <<EOT
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
	<channel>
		<title>Woofer</title>
		<link>$project</link>
		<item>
			<title>Version $version</title>
			<pubDate>$(LC_ALL=C date -u "+%a, %d %b %Y %H:%M:%S +0000")</pubDate>
			<sparkle:version>$version</sparkle:version>
			<sparkle:shortVersionString>$version</sparkle:shortVersionString>
			<sparkle:minimumSystemVersion>$(plutil -extract LSMinimumSystemVersion raw "$root/macos/Info.plist")</sparkle:minimumSystemVersion>
			<description sparkle:format="markdown"><![CDATA[$(sed 's/]]>/]]]]><![CDATA[>/g' "$notes")]]></description>
			<enclosure url="$project/releases/download/v$version/${zip##*/}" length="$(stat -f %z "$zip")" type="application/octet-stream" sparkle:edSignature="$signature"/>
		</item>
	</channel>
</rss>
EOT
