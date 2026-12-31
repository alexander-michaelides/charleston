#!/bin/sh
# Downloads the other projects' bots, at the versions the README's figures are for, into rivals/src.
#   sh rivals/fetch.sh
# coach and room run on Bun (https://bun.sh). tutor needs the .NET 10 SDK, and is built here if you have it.
set -e
cd "$(dirname "$0")"
get() {
  dir=src/${1#*/}
  [ -d "$dir" ] || git clone --quiet "https://github.com/$1.git" "$dir"
  git -C "$dir" checkout --quiet "$2"
}
get 72tefarie-art/mahjongg-ai-engine 28b45f79f551fb71639fa271c075d37eaa8088e6
get wn-mitch/mahjong-engine d10f61be2d777070b46191edca7d6e7dcca57119
get JRAdams472/mahjong-tutor 20c43e5865d4a27770c67aa0d9b65bce3157673a
if command -v dotnet > /dev/null; then dotnet build tutor/tutor.csproj -c Release -o tutor/out --nologo -v quiet; fi
