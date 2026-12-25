# Picks the groups of `examples.json` for the API `$api`, and of their examples those in `$names`, which
# are separated by spaces. Without names, it picks all. A name that no group has is an error.

($names | split(" ")) as $wanted
| map(select(.api == $api)) as $groups
| ($wanted - ($groups | map(.examples[]))) as $unknown
| if $unknown != [] then error("no example for \($api): \($unknown | join(", "))") else . end
| $groups[]
| .examples |= map(select($wanted == [] or IN($wanted[])))
| select(.examples != [])
