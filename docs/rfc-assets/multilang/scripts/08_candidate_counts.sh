#!/bin/bash
# How many repositories meet M1's enumerate.py rule per primary language (counts only; same rule, language swapped;
# no OSI filter in the query, so an upper bound; permissive-only counted with the license: qualifier).
for L in C "C++" Rust Go; do
  q="language:$L stars:50..3000 pushed:>=2024-11-22 fork:false archived:false template:false size:<=204800"
  n=$(gh api -X GET search/repositories -f q="$q" -f per_page=1 --jq .total_count)
  m=0; for lic in mit apache-2.0 bsd-3-clause bsd-2-clause isc zlib unlicense; do
    k=$(gh api -X GET search/repositories -f q="$q license:$lic" -f per_page=1 --jq .total_count); m=$((m+k)); sleep 2.2; done
  echo "$L all=$n permissive_osi(mit/apache/bsd/isc/zlib/unlicense)=$m"
  sleep 2.2
done
