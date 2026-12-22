-- Configurable banned-words / profanity filter (managed in /admin)
ALTER TABLE site_settings
    ADD COLUMN profanity_filter_enabled BOOLEAN NOT NULL DEFAULT TRUE,
    ADD COLUMN blocked_words TEXT NOT NULL DEFAULT E'porra\ncaralho\nputa\nputo\nfilho da puta\nfdp\nbuceta\npiroca\npau no cu\ntomar no cu\narrombado\narrombada\ncuzão\nbosta\nmerda\notario\notaria\nbabaca\nfodase\nfoda-se\nfuder\nfodido\nfodida\nfuck\nfucking\nshit\nbitch\nasshole\nbastard\nmotherfucker\ndickhead\ncunt';
