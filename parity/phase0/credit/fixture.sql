\set ON_ERROR_STOP 1
insert into own_portal.clients (id, organization_id, name, api_key, credit_limit_usd) overriding system value values (1,1,'C1','key-1',60),(2,1,'C2','key-2',40);
insert into own_portal.retail_agencies (id, organization_id, parent_id, name, commission_percent, credit_limit) overriding system value values
 (1,1,null,'root-1',null,0),(2,1,null,'root-2',null,60),(5,1,1,'a5',5,40),(3,1,5,'a3',5,25),(4,1,1,'a4',5,30),(6,1,2,'a6',5,30);
insert into own_portal.retail_agency_closure (ancestor_id, descendant_id, depth) values (1,1,0),(2,2,0),(3,3,0),(4,4,0),(5,5,0),(6,6,0),(1,5,1),(5,3,1),(1,3,2),(1,4,1),(2,6,1);
insert into own_portal.retail_users (id, agency_id, email, full_name, password_hash, role) overriding system value values (1,1,'a@b.c','U','pbkdf2-sha256$x','admin');
insert into own_portal.client_retail_links (client_id, agency_id, credit_source) values (1,1,'client');
create table public.seen (at timestamptz default clock_timestamp(), who text, available numeric);
create view public.available as
 select 'client '||c.id as who, c.credit_limit_usd + coalesce((select sum(amount_usd) from own_portal.client_payments p where p.client_id=c.id),0)
   - coalesce((select sum(amount_usd) from own_portal.client_credit_reservations r where r.client_id=c.id and expires_at>now()),0)
   - coalesce((select sum(l.amount) from own_portal.client_retail_links k join own_portal.retail_ledger l on l.agency_id=k.agency_id where k.client_id=c.id and k.credit_source='client'),0) as available
 from own_portal.clients c
 union all
 select 'agency '||a.id, a.credit_limit - coalesce((select sum(l.amount) from own_portal.retail_ledger l where l.agency_id=a.id),0)
 from own_portal.retail_agencies a where not exists (select 1 from own_portal.client_retail_links k where k.agency_id=a.id and k.credit_source='client');
create procedure public.pay(secs int) language plpgsql as $$
declare stop timestamptz := clock_timestamp() + make_interval(secs => secs); i int := 0;
begin
 while clock_timestamp() < stop loop
  i := i + 1;
  insert into own_portal.client_payments (client_id, amount_usd, recorded_by) select id, 3, 'pay' from own_portal.clients;
  insert into own_portal.retail_ledger (agency_id, kind, amount, currency, created_by) select id, 'payment', -2, 'USD', 'pay' from own_portal.retail_agencies where id=2 or (id<>1 and i%5=0) order by id;
  commit; perform pg_sleep(0.1);
 end loop; end $$;
create procedure public.watch(secs int) language plpgsql as $$
declare stop timestamptz := clock_timestamp() + make_interval(secs => secs);
begin
 while clock_timestamp() < stop loop
  insert into public.seen (who, available) select who, available from public.available;
  commit; perform pg_sleep(0.004);
 end loop; end $$;
create schema nolock;
create function nolock.pg_advisory_xact_lock(int, int) returns void language sql as 'select';
