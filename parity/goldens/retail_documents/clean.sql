-- What the papers need beside the bookings. The script of ../retail_bookings takes out the rest.
DELETE FROM own_portal.retail_booking_invoices WHERE booking_id >= 9000000;
DELETE FROM own_portal.retail_agency_logos WHERE agency_id >= 9000000;
DELETE FROM own_portal.retail_settings WHERE key = 'proforma_vat_percent';
DELETE FROM own_portal.tax_unmapped WHERE name LIKE 'a made-up %';
