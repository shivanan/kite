# Shared by the scripts that sign Kite. Source it.

# The fingerprint of the first valid certificate of a kind, such as "Developer ID Application".
# Not its name, because a renewed certificate has the same name as the old one.
certificate() {
  security find-identity -v -p codesigning | awk -F'"' -v kind="$1:" 'index($2, kind) == 1 && !found { split($1, part, " "); print part[2]; found = 1 }'
}

# The developer team a certificate belongs to.
team_of() {
  security find-certificate -a -Z -p | awk -v want="$1" '/^SHA-1 hash:/ { ours = $3 == want } ours && /^-----BEGIN/, /^-----END/' |
    openssl x509 -noout -subject -nameopt multiline | awk -F' = ' '/organizationalUnitName/ { print $2; exit }'
}

# Signs $2 with certificate $1. The Keychain remembers an app by this rule, so every build from the same team,
# for development or for sharing, counts as the same Kite.
sign() {
  local name=$1 what=$2 team; shift 2
  team=$(team_of "$name")
  [[ -n "$team" ]] || { echo "Could not read the team of certificate $name." >&2; return 1; }
  codesign --force --sign "$name" --identifier app.kite.mail \
    -r="designated => identifier \"app.kite.mail\" and anchor apple generic and certificate leaf[subject.OU] = \"$team\"" "$@" "$what"
}
