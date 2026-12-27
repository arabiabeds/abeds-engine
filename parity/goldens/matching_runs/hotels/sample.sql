-- The hotels that the regular comparison looks at: those of a coast that many hotels have, and some of a supplier that has
-- them all over the world.
SELECT DISTINCT m.hotel_id
FROM own_portal.hotel_members m
JOIN own_portal.properties p USING (property_id)
JOIN own_portal.suppliers s ON s.id = p.supplier_id
WHERE p.latitude BETWEEN 27 AND 28.2 AND p.longitude BETWEEN 33.6 AND 34.6
   OR s.code = 'hyperguest' AND right(m.hotel_id, 1) IN ('1', '4', '7')
ORDER BY m.hotel_id
