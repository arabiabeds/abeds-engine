-- Properties, rooms and regions whose documents have what the copied ones never do. Every id starts with
-- `made-up`, none belongs to a hotel or a region of the copy, so no search finds them. It can run again.
SET search_path = own_portal, public;
DELETE FROM properties WHERE property_id LIKE 'made-up%';
DELETE FROM regions WHERE region_id LIKE 'made-up%';

INSERT INTO properties (property_id, name, category_name, city, country_code, star_rating, checkin_begin, checkin_end, checkout_time,
                        spoken_languages, amenities, policies, fees, raw_payload, payload_meta) VALUES
('made-up-1', 'Zzyzx 100%_sure\', 'Villa Resort', '50%_off', 'zz', 5, '3:00 PM', '11:00 PM', '11:00 AM', '{en,"a b"}',
 '[{"name": " Pool "}, {"id": "7", "name": "Zoo"}, {"id": "2", "name": "Zoo"}, {"name": " "}, {"name": "Free WiFi"}]',
 '{"checkin": "<p>Come &amp; see</p><p>- the sea</p>", "empty": "<p> </p>", "number": 5.50, "large": 123456789012345678901234, "flag": true, "nothing": null,
   "list": ["<b>x</b>", 1], "inner": {"a": "<ul><li>x", "b": 2, "c": "", "deeper": {}}, "<key>": "a <b>bold</b> & <i>plain</i> < text"}',
 '{"mandatory": "<ul class=\"x\"><LI>One<br/>Two</LI><li>• Three · four</li><li>* five*</li><li>*six</li><li>-7 °C</li><li>– eight</li></ul >nine<link>ten</p >&nbsp;&#8226; eleven &#x80;&notin;&notit; &lt;b&gt;",
   "optional": 7}',
 '{"checkin": "from three", "checkout": {"instructions": "<p>Leave</p> the key"},
   "rooms": {"b": {"id": "made-up-b", "name": "By id", "descriptions": {"overview": "<ul><li>a</li><li>b</li></ul>"}, "occupancy": {"max_allowed": {"total": 0, "adults": 3, "children": 1}},
                   "bed_groups": {"2": {"description": "2 Twin"}, "1": {"description": "1 King"}, "0": {"description": ""}}, "area": {"square_meters": 20.5, "square_feet": null},
                   "amenities": {"1": {"id": "1", "name": "Free WiFi"}, "2": {"id": "2", "name": "wifi"}, "3": {"id": "3", "name": " Quill "}, "4": {"id": "4", "name": ""}},
                   "images": [{"caption": "Bed", "hero_image": true, "category": 21001, "links": {"350px": {"href": "https://img.example/b"}}}, {"links": {}}]},
             "a": {"name": "By key"}}}', NULL),
('made-up-2', 'Zzyzx rooms', 'Hostel', 'Zzyzx', 'ZZ', NULL, NULL, NULL, NULL, NULL, '{"9": {"name": "Spa"}, "8": {"id": "08", "name": "Casino"}}', '[]', NULL,
 '{"checkin": {"instructions": "<ul><li>One</li><li>Two</li></ul>", "special_instructions": 5, "min_age": 18.5}, "checkout": [], "images": [{"links": {"70px": {"href": "small"}}, "category": 100000.0}, {"links": {"1000px": {"href": "large"}}, "hero_image": true}],
   "rooms": {"1": {"id": "made-up-r1", "name": "Sent", "descriptions": {"overview": "Sent overview"}, "bed_groups": {"1": {"description": "Sent bed"}}, "occupancy": {"max_allowed": {"total": 5, "adults": 4, "children": 3}}, "area": {"square_meters": 11, "square_feet": 118},
                   "amenities": {"1": {"name": "Balcony"}}, "images": [{"links": {"1000px": {"href": "room"}}}]},
             "2": {"id": "made-up-r2", "name": "Sent", "descriptions": {"overview": "Sent overview"}, "bed_groups": {"1": {"description": "Sent bed"}}, "occupancy": {"max_allowed": {"total": 5, "adults": 4, "children": 3}}, "area": {"square_meters": 11, "square_feet": 118}, "amenities": {"1": {"name": "Balcony"}}},
             "9": {"id": "made-up-r9", "name": "Never imported"}}}', NULL),
('made-up:3', 'Zzyzx other supplier', '', NULL, NULL, 4.4, NULL, NULL, NULL, '{}', 'null', '{"checkin": 5}', 'null',
 '{"checkin": {"instructions": "Not ours", "min_age": -1}, "checkout": {"instructions": null}, "rooms": {"1": {"name": 5}, "2": {"name": "Good"}}}', NULL),
('made-up:4', 'Zzyzx times', 'Apartment', 'Zzyzx Bay', '', 4.5, '14:00', '23:00', '12:00', NULL, NULL, '{"checkin": "<p></p>"}', '{}', NULL, NULL),
('made-up:5', 'Zzyzx begin only', NULL, '', 'ZZ', 0, '14:00', NULL, NULL, NULL, NULL, NULL, NULL,
 '{"checkin": {"MIN_AGE": 21.0, "instructions": "a", "Special_Instructions": "<br>b<br>c"}, "z": "<&>", "rank": 1, "dates": {"updated": "2026-01-02"}}', '{"rank": 7}');

INSERT INTO rooms (room_id, property_id, name, descriptions, amenities, bed_groups, occupancy, area_sq_m, area_sq_ft) VALUES
('made-up-r1', 'made-up-2', 'Everything missing', NULL, NULL, NULL, NULL, NULL, NULL),
('made-up-r2', 'made-up-2', 'Everything there', '{"overview": "<p>Own</p>"}', '{"1": {"id": "1", "name": "Quill"}, "2": {"id": "2", "name": "Kitchen"}}',
 '{"1": {"description": "Own b"}, "2": {"description": "Own a"}}', '{"max_allowed": {"total": 2, "adults": 1, "children": 1}}', 30.25, 325.6),
('made-up-r3', 'made-up-2', 'Not in the document', '{"overview": 5}', NULL, '["x"]', '{"max_allowed": {"total": -1}}', 0, NULL);
INSERT INTO room_tags (room_id, property_id, bed_summary, bathroom_type, max_occupancy, max_adults, max_children)
    VALUES ('made-up-r3', 'made-up-2', 'Tagged bed', 'Shared', 4, 2, 2);

INSERT INTO regions (region_id, type, name, name_full, country_code, country_subdivision_code, iata_airport_code, center_latitude, center_longitude, polygon, ancestors) VALUES
('made-up-1', 'City', 'Zzyzx', NULL, 'ZZ', 'ZZ-1', 'ZZY', NULL, NULL, 'null', '[{"id": "2", "region_id": "1", "name": "<&>", "name_full": "Above", "type": "country", "country_code": "ZZ", "center_latitude": 1.50, "center_longitude": null, "property_count": 3}, {"ID": "5"}]'),
('made-up-2', 'multi_city_vicinity', 'Zzyzx 50%_off\', 'Zzyzx, all of it', NULL, NULL, NULL, 1.5, -2.25, '{"type": "Polygon", "coordinates": [[[1.10, 2], [3, 4e2]]], "note": "a <b>"}', '{"id": "1"}'),
('made-up-3', ' airport ', 'zzyzx', '', NULL, NULL, NULL, NULL, NULL, NULL, '[{"id": "1"}, {"id": 5}]');
INSERT INTO region_properties (region_id, property_id) VALUES ('made-up-1', 'made-up-1'), ('made-up-1', 'made-up-2'), ('made-up-2', 'made-up-1'), ('made-up-3', 'made-up-1');
