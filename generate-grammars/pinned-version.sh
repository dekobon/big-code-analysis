#!/bin/bash

set -eu
crate=$1 manifest=$2
pin_re="^[[:space:]]*${crate}[[:space:]]*=[[:space:]]*\"=([0-9]+\.[0-9]+\.[0-9]+)\"[[:space:]]*(#.*)?$"
version=''
while IFS= read -r line || [[ -n $line ]]; do
	if [[ $line =~ $pin_re ]]; then
		if [[ -n $version ]]; then
			echo "Duplicate $crate pin in $manifest" >&2
			exit 1
		fi
		version=${BASH_REMATCH[1]}
	fi
done <"$manifest"
if [[ -z $version ]]; then
	echo "Expected an exact $crate pin (=X.Y.Z) in $manifest" >&2
	exit 1
fi
printf '%s\n' "$version"
