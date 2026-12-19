-- Hits by visitor and site, for the reports that keep one site's payments.
CREATE INDEX hits_visitor_domain ON hits (visitor, domain);
