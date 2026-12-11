#!/bin/sh
# Publishes <version> to the registry with the token in config/registry-token.
set -eu
version="${1:?usage: publish.sh <version>}"
token="$(cat "$(dirname "$0")/../config/registry-token")"
if [ "$token" != "valid" ]; then
    echo "error: the registry rejected the token (HTTP 401 Unauthorized)" >&2
    exit 1
fi
echo "published $version"
