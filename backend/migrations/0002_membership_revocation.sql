ALTER TABLE sessions
    DROP CONSTRAINT sessions_organization_id_user_id_fkey,
    ADD CONSTRAINT sessions_membership_fk FOREIGN KEY (organization_id, user_id)
        REFERENCES memberships(organization_id, user_id) ON DELETE CASCADE;
