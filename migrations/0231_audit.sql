CREATE SEQUENCE olympus.audit_event_seq;
CREATE TABLE olympus.audit_event (id uuid PRIMARY KEY, seq bigint NOT NULL UNIQUE, project_id uuid REFERENCES olympus.project(id), actor text NOT NULL, event_name text NOT NULL CHECK(event_name ~ '^[a-z_]+\.[a-z_]+\.[a-z_]+$'), schema_version int NOT NULL, payload jsonb NOT NULL, occurred_at timestamptz NOT NULL, prev_hash bytea NOT NULL CHECK(octet_length(prev_hash)=32), row_hash bytea NOT NULL CHECK(octet_length(row_hash)=32));
CREATE FUNCTION olympus.audit_hash(prev bytea, seq bigint, id uuid, project_id uuid, actor text, event_name text, schema_version int, payload jsonb, occurred_at timestamptz) RETURNS bytea LANGUAGE sql IMMUTABLE AS $$ SELECT sha256(convert_to(concat_ws('|', encode(prev,'hex'), seq, id, coalesce(project_id::text,''), actor, event_name, schema_version, payload::text, (extract(epoch from occurred_at)*1000000)::bigint), 'UTF8')) $$;
CREATE FUNCTION olympus.audit_event_chain_fn() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 PERFORM pg_advisory_xact_lock(7283001);
 NEW.seq := nextval('olympus.audit_event_seq');
 SELECT row_hash INTO NEW.prev_hash FROM olympus.audit_event ORDER BY seq DESC LIMIT 1;
 NEW.prev_hash := coalesce(NEW.prev_hash, decode(repeat('00',32),'hex'));
 NEW.row_hash := olympus.audit_hash(NEW.prev_hash, NEW.seq, NEW.id, NEW.project_id, NEW.actor, NEW.event_name, NEW.schema_version, NEW.payload, NEW.occurred_at);
 RETURN NEW;
END $$;
CREATE TRIGGER audit_event_chain BEFORE INSERT ON olympus.audit_event FOR EACH ROW EXECUTE FUNCTION olympus.audit_event_chain_fn();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.audit_event FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TABLE olympus.audit_checkpoint (checkpoint_date date PRIMARY KEY, last_seq bigint NOT NULL, last_hash bytea NOT NULL, row_count bigint NOT NULL, created_at timestamptz NOT NULL);
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.audit_checkpoint FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
