from aliastry.cli import main


def test_cli_tokens_and_key(tmp_path, capsys, monkeypatch):
    db = str(tmp_path / "c.sqlite3")
    assert main(["generate-ssn-key"]) == 0
    key = capsys.readouterr().out.strip()
    assert len(key) >= 48
    monkeypatch.setenv("ALIASTRY_SSN_KEY", key)
    assert main(["--database", db, "create-token", "--actor", "ops", "--role", "admin"]) == 0
    token = capsys.readouterr().out.strip()
    assert main(["--database", db, "list-tokens"]) == 0
    assert token not in capsys.readouterr().out
    assert main(["--database", db, "serve", "--host", "0.0.0.0"]) == 2  # noqa: S104 - asserting refusal


def test_cli_key_file(tmp_path, monkeypatch, capsys):
    keyfile = tmp_path / "ssn.key"
    keyfile.write_text("k" * 40)
    monkeypatch.setenv("ALIASTRY_SSN_KEY_FILE", str(keyfile))
    assert main(["--database", str(tmp_path / "x.sqlite3"), "migrate-legacy", "--from", str(tmp_path / "none"),
                 "--to", str(tmp_path / "y.sqlite3")]) == 2
