-- Why a call that did not work ended as it did, for its service's owner.
ALTER TABLE service_calls ADD COLUMN reason TEXT;
ALTER TABLE service_wakes ADD COLUMN last_reason TEXT;
