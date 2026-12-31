# A very bad player for testing: it passes and throws the first tiles it holds, and never calls.
while IFS= read -r question; do
  tiles=$(printf '%s' "$question" | sed 's/.*"rack":\[\([^]]*\).*/\1/; s/"//g; s/,/ /g')
  case $question in
    *'"ask":"pass"'*)
      picked=
      for t in $tiles; do
        [ "$t" = J ] || picked="$picked $t"
        [ "$(echo $picked | wc -w)" -eq 3 ] && break
      done
      echo $picked ;;
    *'"ask":"throw"'*) echo "${tiles%% *}" ;;
    *'"ask":"call"'*) echo 0 ;;
    *) echo ;;
  esac
done
