#!/usr/bin/env python3
"""Проверяет, что репозиторий и harness не расходятся. Без зависимостей."""
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
errors, warnings = [], []
tracked = subprocess.check_output(["git", "ls-files"], cwd=ROOT, text=True, encoding="utf-8").splitlines()


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


junk = [p for p in tracked if re.search(r"(^|/)(node_modules|target|dist)/|^src-tauri/gen/", p)]
if junk:
    errors.append(f"в git лежат генерируемые файлы: {len(junk)} шт., например {junk[0]}")

for path in tracked:
    if path.startswith("frontend/src/") and path.endswith((".ts", ".tsx")) and ".test." not in path:
        for number, line in enumerate(read(path).splitlines(), 1):
            code = line.split("//")[0]
            # window.confirm разрешён только в демо-ветке `: window.confirm(`
            if re.search(r"(?<![\w.])(confirm|alert|prompt)\(|window\.(alert|prompt)\(", code) and "function" not in code:
                errors.append(f"{path}:{number}: системный диалог напрямую; используйте await ask()")

# Упомянутые в документах файлы должны существовать (по полному пути или имени).
names = {pathlib.PurePosixPath(p).name for p in tracked}
docs = ["AGENTS.md", "harness/README.md", "harness/recipes.md", "harness/observations.md"]
for doc in docs:
    for ref in re.findall(r"`([\w./-]+\.(?:rs|tsx?|md|toml|ya?ml|sh|ps1))`", read(doc)):
        if ref not in names and not (ROOT / ref).exists():
            errors.append(f"{doc}: ссылка на несуществующий файл {ref}")

for skill in sorted((ROOT / ".agents/skills").glob("*/SKILL.md")):
    head = skill.read_text(encoding="utf-8").split("---")
    if len(head) < 3 or f"name: {skill.parent.name}" not in head[1] or "description:" not in head[1]:
        errors.append(f"{skill.relative_to(ROOT)}: неверный frontmatter")

license_text = read("LICENSE")
if 'license = "MIT"' in read("Cargo.toml") and "GNU GENERAL PUBLIC LICENSE" in license_text:
    warnings.append("Cargo.toml заявляет MIT, а LICENSE содержит GPL: нужно решение владельца")

for message in warnings:
    print("WARN ", message)
for message in errors:
    print("ERROR", message)
print(f"harness_check: ошибок {len(errors)}, предупреждений {len(warnings)}")
sys.exit(1 if errors else 0)
