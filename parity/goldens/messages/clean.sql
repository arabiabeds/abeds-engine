-- Takes out what the recorder and the test of these recordings write.
DELETE FROM own_portal.property_messages WHERE itinerary_id LIKE '10888%' OR itinerary_id LIKE 'TEST-%';
DELETE FROM own_portal.bookings WHERE booking_id LIKE 'ABD-BKG-PARITY%';
