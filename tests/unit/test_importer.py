from everdo_mcp.importer import HeadlessImporter


def test_document_outlives_the_dialog_until_the_write_is_confirmed(tmp_path, monkeypatch):
    path = tmp_path / "import.json"
    importer = HeadlessImporter("http://unused", ":0", path)
    monkeypatch.setattr(importer, "_attempt", lambda build: importer._write_document(build()))
    seen = []
    importer.run(lambda: {"items": []}, lambda: seen.append(path.read_text()))
    assert seen == ['{"items": []}']
    assert not path.exists()
