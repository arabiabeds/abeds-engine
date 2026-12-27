-- What the places of the open map are made of: the properties of another supplier around those of properties.sql.
SELECT jsonb_build_object(
    'property_id', p.property_id, 'supplier', s.code, 'name', p.name, 'city', p.city, 'country_code', p.country_code,
    'phone', p.phone, 'latitude', p.latitude, 'longitude', p.longitude)
FROM own_portal.properties p
JOIN own_portal.suppliers s ON s.id = p.supplier_id
WHERE s.code = 'juniper' AND p.country_code IN ('JO', 'OM', 'BH') AND p.latitude <> 0 AND p.longitude <> 0
ORDER BY p.property_id
