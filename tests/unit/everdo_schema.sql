CREATE TABLE item_type (
        id TEXT PRIMARY KEY,
        description TEXT NOT NULL
    );
CREATE TABLE item_list (
        id TEXT PRIMARY KEY,
        description TEXT NOT NULL
    );
CREATE TABLE item (
            id BLOB PRIMARY KEY,
            title VARCHAR(255) NOT NULL,
            note TEXT(100000),
            type VARCHAR(1) NOT NULL REFERENCES item_type(id),
            list VARCHAR(1) NOT NULL REFERENCES item_list(id),
            created_on INTEGER NOT NULL DEFAULT CURRENT_TIMESTAMP,
            is_focused INTEGER NOT NULL DEFAULT 0,
            completed_on INTEGER,
            schedule VARCHAR NULL,
            recurrent_task_id INTEGER,
            repeated_on INTEGER NULL,
            due_date INTEGER,
            start_date INTEGER,
            parent_id BLOB NULL,
            time INTEGER NULL,
            energy INTEGER NULL,
            position_global INTEGER,
            position_parent INTEGER,
            position_child INTEGER,
            position_focus INTEGER
        , contact_id BLOB NULL, num_parallel_actions INTEGER NULL, sync_id VARCHAR(255) NULL, removed_ts INTEGER NULL, changed_ts INTEGER NULL, title_ts INTEGER NULL, note_ts INTEGER NULL, list_ts INTEGER NULL, type_ts INTEGER NULL, start_date_ts INTEGER NULL, time_ts INTEGER NULL, energy_ts INTEGER NULL, schedule_ts INTEGER NULL, contact_id_ts INTEGER NULL, due_date_ts INTEGER NULL, parent_id_ts INTEGER NULL, is_focused_ts INTEGER NULL, completed_on_ts INTEGER NULL, position_global_ts INTEGER NULL, position_parent_ts INTEGER NULL, position_child_ts INTEGER NULL, position_focus_ts INTEGER NULL, num_parallel_actions_ts INTEGER NULL, tags_changed_ts INTEGER NULL, hide_note INTEGER NULL, notification_time INTEGER NULL, notification_time_ts INTEGER NULL);
CREATE INDEX idx_item_type ON item(type);
CREATE INDEX idx_item_list ON item(list);
CREATE INDEX idx_item_parentid ON item(parent_id);
CREATE TABLE tag_type (
        id TEXT PRIMARY KEY,
        description TEXT NOT NULL
    );
CREATE TABLE tag (
        id BLOB PRIMARY KEY,
        type VARCHAR(1) NOT NULL REFERENCES tag_type(id),
        title VARCHAR(50) NOT NULL,
        color INTEGER
    , created_on INTEGER NULL, changed_ts INTEGER NULL, removed_ts INTEGER NULL, title_ts INTEGER NULL, color_ts INTEGER NULL, type_ts INTEGER NULL);
CREATE INDEX idx_tag_type ON tag(type);
CREATE TABLE tagitem (
        tag_id BLOB,
        item_id BLOB,
        PRIMARY KEY (tag_id, item_id)
    );
CREATE INDEX idx_tagitem_itemid ON tagitem(item_id);
CREATE TABLE sync_history (
        id INTEGER PRIMARY KEY,
        ts INTEGER NOT NULL
    );
CREATE TABLE deletion (
        sync_id VARCHAR(255) PRIMARY KEY,
        ts INTEGER NOT NULL,
        entity_type VARCHAR(1) NOT NULL
    );
CREATE INDEX idx_sync_history_ts on sync_history(ts);
CREATE INDEX idx_deletion_ts on deletion(ts);
CREATE INDEX idx_tagitem_tagid ON tagitem(tag_id);
CREATE TABLE scheduler_timestamp (
        value INT
    );
CREATE INDEX idx_item_changed_ts ON item(changed_ts);
CREATE INDEX idx_tag_changed_ts ON tag(changed_ts);
CREATE INDEX idx_item_sync_id ON item(sync_id);
CREATE INDEX idx_item_recurrent_task_id ON item(recurrent_task_id);
CREATE INDEX idx_item_due_date ON item(due_date);
