-- Does the catalogue of the whole company know the ids of a supplier's list?
--
-- This compares numbers, and the numbers of all suppliers look alike. On one
-- list 5,728 of 5,862 ids were found, in 20,971 pairs, on average 5,272 km from
-- where the hotel is, and 2 pairs were within 500 m. What makes the result safe
-- is the `codes` step of `match:hotel-list`: it takes only an id that leads to
-- one of our hotels, that is close by, and that is from a numbering which the
-- settings name. This file only gathers what there is to check.
--
-- `expedia`, `expedia_rapid` and `expedia_site` are three numberings. The codes
-- of our own Expedia hotels are those of expedia_rapid.
--
-- An operator runs it, read-only. The service itself never reads that catalogue.
--
-- Input:  codes.txt, one id of the supplier in a line, in the working directory
-- Output: code_hits.csv (code,namespace,hotel_id,hotel_name,lat,lng,eps_code,jp_code)
--
-- A read-only session cannot have a temporary table, so the ids travel in one
-- psql variable, and COPY ... TO STDOUT goes into the file by \o.
\set codes `cat codes.txt`
\pset footer off
\o code_hits.csv
COPY (
  SELECT s.code, s.supplier AS namespace, h.hotel_id, h.display_name AS hotel_name,
         CASE WHEN h.lat ~ '^-?[0-9.]+$' THEN h.lat ELSE '' END AS lat,
         CASE WHEN h.lng ~ '^-?[0-9.]+$' THEN h.lng ELSE '' END AS lng,
         COALESCE(h.eps_code, '') AS eps_code, COALESCE(h.jp_code, '') AS jp_code
  FROM catalog.hotel_supplier_codes s
  JOIN catalog.hotels h ON h.hotel_id = s.hotel_id
  WHERE s.code = ANY (string_to_array(:'codes', E'\n'))
) TO STDOUT WITH (FORMAT csv, HEADER);
\o

-- A first look at each numbering. Thousands of hits are a coincidence until the
-- distance says otherwise.
SELECT s.supplier, count(*) AS hits,
       count(*) FILTER (WHERE h.eps_code IS NOT NULL OR h.jp_code IS NOT NULL) AS bridgeable
FROM catalog.hotel_supplier_codes s
JOIN catalog.hotels h ON h.hotel_id = s.hotel_id
WHERE s.code = ANY (string_to_array(:'codes', E'\n'))
GROUP BY 1 ORDER BY 2 DESC;
