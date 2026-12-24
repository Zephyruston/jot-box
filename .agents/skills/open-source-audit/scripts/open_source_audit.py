#!/usr/bin/env python3
"""Audit a repository for open-source privacy and exposure risks.

The helper is intentionally read-only. It reports masked evidence and never
prints raw credentials, local usernames, or personal email addresses.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
from dataclasses import asdict, dataclass
from pathlib import Path

MAX_FILE_BYTES = 1_000_000
MAX_HISTORY_BLOBS = 4000
BUILD_DIRS = frozenset(
    {
        ".cache",
        ".git",
        ".mypy_cache",
        ".next",
        ".pytest_cache",
        ".ruff_cache",
        ".tox",
        ".venv",
        "__pycache__",
        "build",
        "dist",
        "node_modules",
        "target",
        "venv",
    }
)
SEVERITY_ORDER = {"info": 0, "low": 1, "medium": 2, "high": 3}

HOME_PLACEHOLDERS = frozenset(
    {
        "dummy",
        "example",
        "me",
        "root",
        "runner",
        "someone",
        "tester",
        "testuser",
        "u",
        "user",
        "username",
        "yourname",
    }
)
PLACEHOLDER_RE = re.compile(
    r"example|sample|dummy|fake|changeme|placeholder|redact|test[-_]?|your[_-]|xxxx",
    re.IGNORECASE,
)
EMAIL_RE = re.compile(r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b")
HOME_PATH_RE = re.compile(r"(?<![\w/])(?:/home/|/Users/)([A-Za-z0-9_.-]+)")
WINDOWS_USER_RE = re.compile(r"(?i)\b[A-Z]:\\Users\\([^\\\s\"']+)")
INTERNAL_IP_RE = re.compile(
    r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}"
    r"|192\.168\.\d{1,3}\.\d{1,3}"
    r"|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b"
)
URL_AUTH_RE = re.compile(r"https?://[^/\s:@\"']+:[^/\s@\"']+@[^\s\"']+")
SENSITIVE_IGNORED_RE = re.compile(
    r"(^|/)(\.env(\..*)?|.*\.(pem|key|p12|pfx|keystore|sqlite|db|log|png|jpe?g|webp|pdf|zip|bak)"
    r"|id_rsa|id_ed25519|credentials.*|.*secret.*|.*token.*)$",
    re.IGNORECASE,
)
RESERVED_EMAIL_DOMAINS = (".example", ".invalid", ".local", ".test", "example.com", "example.net", "example.org")
TOKEN_RULES = (
    ("private-key", "high", re.compile(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----")),
    ("aws-access-key", "high", re.compile(r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b")),
    ("github-token", "high", re.compile(r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,})\b")),
    ("api-key", "high", re.compile(r"\b(?:sk-ant-[A-Za-z0-9_-]{20,}|sk-[A-Za-z0-9_-]{20,}|AIza[0-9A-Za-z_-]{35})\b")),
    ("slack-token", "high", re.compile(r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b")),
    ("db-uri-password", "high", re.compile(r"\b(?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis|amqp)://[^:/\s]+:[^@/\s]+@")),
    ("bearer-token", "high", re.compile(r"(?i)\bAuthorization\s*:\s*Bearer\s+[A-Za-z0-9._~+/-]{16,}")),
)


@dataclass(frozen=True)
class Finding:
    rule: str
    severity: str
    path: str
    line: int | None
    message: str
    evidence: str = ""
    source: str = "worktree"


def mask_email(value: str) -> str:
    local, _, domain = value.partition("@")
    return f"{local[:1]}***@{domain[:1]}***"


def mask_token(value: str) -> str:
    if len(value) <= 8:
        return "***"
    return f"{value[:4]}...({len(value)} chars)"


def mask_url(value: str) -> str:
    return re.sub(r"://([^:/@\s]+):[^@\s]+@", "://***:***@", value)


def mask_path(value: str) -> str:
    value = re.sub(r"(/home/|/Users/)[A-Za-z0-9_.-]+", r"\1*", value)
    return re.sub(r"(?i)(Users\\)[^\\\s]+", r"\1*", value)


def _is_placeholder_home(user: str) -> bool:
    return user.lower() in HOME_PLACEHOLDERS or all(char in ".-_" for char in user)


def _is_placeholder_email(email: str) -> bool:
    lowered = email.lower()
    local, _, domain = lowered.partition("@")
    if any(lowered.endswith(reserved) for reserved in RESERVED_EMAIL_DOMAINS):
        return True
    if domain in {"users.noreply.github.com", "noreply.github.com"}:
        return True
    if local == "git" and domain in {"github.com", "gitlab.com", "bitbucket.org"}:
        return True
    return "noreply" in local or "no-reply" in local


def scan_text(text: str, path: str, *, source: str = "worktree") -> list[Finding]:
    """Scan text line by line and return masked findings."""
    findings: list[Finding] = []
    seen: set[tuple[str, int, str]] = set()

    def add(rule: str, severity: str, line_no: int, message: str, evidence: str) -> None:
        key = (rule, line_no, evidence)
        if key not in seen:
            seen.add(key)
            findings.append(Finding(rule, severity, path, line_no, message, evidence, source))

    for line_no, line in enumerate(text.splitlines(), 1):
        for match in HOME_PATH_RE.finditer(line):
            user = match.group(1)
            if not _is_placeholder_home(user):
                add(
                    "home-path",
                    "low",
                    line_no,
                    "local username or absolute home path",
                    mask_path(match.group(0)),
                )
        for match in WINDOWS_USER_RE.finditer(line):
            user = match.group(1)
            if not _is_placeholder_home(user):
                add(
                    "windows-user-path",
                    "low",
                    line_no,
                    "local Windows user path",
                    mask_path(match.group(0)),
                )
        for match in EMAIL_RE.finditer(line):
            email = match.group(0)
            if not _is_placeholder_email(email):
                add("personal-email", "low", line_no, "email address may be personal", mask_email(email))
        for match in INTERNAL_IP_RE.finditer(line):
            add("internal-ip", "low", line_no, "internal network address", match.group(0))
        for match in URL_AUTH_RE.finditer(line):
            add("url-basic-auth", "high", line_no, "URL contains credentials", mask_url(match.group(0)))
        for rule, severity, pattern in TOKEN_RULES:
            for match in pattern.finditer(line):
                value = match.group(0)
                if PLACEHOLDER_RE.search(value):
                    continue
                add(rule, severity, line_no, "possible hardcoded credential", mask_token(value))
    return findings


def _run_git(root: Path, *args: str, input_text: str | None = None) -> subprocess.CompletedProcess[str] | None:
    try:
        return subprocess.run(
            ["git", "-C", str(root), *args],
            input=input_text,
            capture_output=True,
            text=True,
            timeout=60,
        )
    except (OSError, subprocess.SubprocessError):
        return None


def _git_repo_root(path: Path) -> Path | None:
    result = _run_git(path, "rev-parse", "--show-toplevel")
    if result is None or result.returncode != 0:
        return None
    top = result.stdout.strip()
    return Path(top).resolve() if top else None


def _worktree_files(root: Path, is_git: bool) -> list[Path]:
    files: set[Path] = set()
    if is_git:
        result = _run_git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
        if result is not None and result.returncode == 0:
            for item in result.stdout.split("\0"):
                if item:
                    files.add(root / item)
    else:
        for current, dirs, names in os.walk(root):
            dirs[:] = [name for name in dirs if name not in BUILD_DIRS]
            for name in names:
                files.add(Path(current) / name)
    return sorted(path for path in files if path.exists() or path.is_symlink())


def _scan_worktree(root: Path, is_git: bool) -> tuple[list[Finding], int, int]:
    findings: list[Finding] = []
    scanned = 0
    skipped = 0
    for path in _worktree_files(root, is_git):
        if path.is_symlink() or not path.is_file():
            continue
        try:
            data = path.read_bytes()
        except OSError:
            skipped += 1
            continue
        if len(data) > MAX_FILE_BYTES or b"\0" in data[:4096]:
            skipped += 1
            continue
        rel = path.relative_to(root).as_posix()
        findings.extend(scan_text(data.decode("utf-8", errors="replace"), rel))
        scanned += 1
    return findings, scanned, skipped


def _ignored_entries(root: Path) -> list[str]:
    result = _run_git(root, "status", "--porcelain=v1", "--ignored", "-z")
    if result is None or result.returncode != 0:
        return []
    entries: list[str] = []
    for record in result.stdout.split("\0"):
        if record.startswith("!! "):
            entries.append(record[3:])
    return entries


def _check_ignored_and_symlinks(root: Path, is_git: bool) -> tuple[list[Finding], list[str]]:
    findings: list[Finding] = []
    ignored = _ignored_entries(root) if is_git else []
    for entry in ignored:
        if SENSITIVE_IGNORED_RE.search(entry):
            findings.append(
                Finding(
                    "ignored-sensitive-file",
                    "low",
                    entry,
                    None,
                    "ignored file may contain local data; do not archive the worktree",
                    "",
                    "ignored",
                )
            )

    candidates: set[Path] = set(_worktree_files(root, is_git))
    for entry in ignored:
        target = root / entry
        if target.name.rstrip("/") in BUILD_DIRS:
            continue
        if target.is_dir() and not target.is_symlink():
            for current, dirs, names in os.walk(target):
                dirs[:] = [name for name in dirs if name not in BUILD_DIRS]
                candidates.update(Path(current) / name for name in names)
        else:
            candidates.add(target)

    for path in sorted(candidates):
        if not path.is_symlink():
            continue
        try:
            link_target = os.readlink(path)
            resolved = (path.parent / link_target).resolve()
        except OSError:
            continue
        rel = path.relative_to(root).as_posix()
        outside = Path(link_target).is_absolute() or not resolved.is_relative_to(root.resolve())
        if outside:
            findings.append(
                Finding(
                    "symlink-outside-repo",
                    "medium",
                    rel,
                    None,
                    "symlink points outside the repository; may expose local paths if archived",
                    mask_path(link_target),
                    "ignored" if any(rel.startswith(item.rstrip("/")) for item in ignored) else "worktree",
                )
            )
    return findings, ignored


def _git_metadata(root: Path) -> tuple[dict[str, object], list[Finding]]:
    findings: list[Finding] = []
    branch_result = _run_git(root, "branch", "--show-current")
    branch = branch_result.stdout.strip() if branch_result and branch_result.returncode == 0 else ""
    log_result = _run_git(root, "log", "--all", "--format=%h%x1f%an%x1f%ae%x1f%cn%x1f%ce")
    commits = 0
    identities: dict[str, dict[str, object]] = {}
    if log_result is not None and log_result.returncode == 0:
        for line in log_result.stdout.splitlines():
            parts = line.split("\x1f")
            if len(parts) != 5:
                continue
            commits += 1
            commit, an, ae, cn, ce = parts
            for role, name, email in (("author", an, ae), ("committer", cn, ce)):
                item = identities.setdefault(
                    email,
                    {"names": set(), "roles": set(), "count": 0, "sample": commit},
                )
                names = item["names"]
                roles = item["roles"]
                if isinstance(names, set):
                    names.add(name)
                if isinstance(roles, set):
                    roles.add(role)
                item["count"] = int(item["count"]) + 1

    for email, item in sorted(identities.items()):
        if _is_placeholder_email(email):
            continue
        roles = ", ".join(sorted(item["roles"])) if isinstance(item["roles"], set) else ""
        findings.append(
            Finding(
                "commit-email",
                "low",
                "(git author)",
                None,
                f"commit {roles} email may be personal/public",
                mask_email(email),
                "git",
            )
        )

    remotes_result = _run_git(root, "remote", "-v")
    remotes: list[str] = []
    if remotes_result is not None and remotes_result.returncode == 0:
        for line in remotes_result.stdout.splitlines():
            parts = line.split()
            if len(parts) >= 2 and parts[1] not in remotes:
                remotes.append(parts[1])
                if re.search(r"https?://[^/\s:@]+:[^/\s@]+@", parts[1]):
                    findings.append(
                        Finding(
                            "remote-credentials",
                            "high",
                            "(git remote)",
                            None,
                            "remote URL contains embedded credentials",
                            mask_url(parts[1]),
                            "git",
                        )
                    )

    stash_result = _run_git(root, "stash", "list")
    stashes = len(stash_result.stdout.splitlines()) if stash_result and stash_result.returncode == 0 else 0
    if stashes:
        findings.append(
            Finding(
                "git-stash",
                "low",
                "(git stash)",
                None,
                f"{stashes} stash entr{'y' if stashes == 1 else 'ies'} may contain private work",
                "",
                "git",
            )
        )

    unreachable = 0
    fsck_result = _run_git(root, "fsck", "--no-reflogs", "--unreachable", "--no-progress")
    if fsck_result is not None and fsck_result.returncode in (0, 1):
        unreachable = sum(1 for line in fsck_result.stdout.splitlines() if line.startswith("unreachable "))
    if unreachable:
        findings.append(
            Finding(
                "git-unreachable-objects",
                "low",
                "(git history)",
                None,
                "unreachable objects remain in .git; run git reflog expire --expire=now --all && git gc --prune=now before sharing .git",
                f"{unreachable} unreachable",
                "git",
            )
        )

    authors = [
        {
            "names": sorted(item["names"]) if isinstance(item["names"], set) else [],
            "roles": sorted(item["roles"]) if isinstance(item["roles"], set) else [],
            "masked_email": mask_email(email),
            "count": item["count"],
        }
        for email, item in sorted(identities.items())
    ]
    metadata: dict[str, object] = {
        "branch": branch,
        "commits": commits,
        "authors": authors,
        "remotes": remotes,
        "stashes": stashes,
        "unreachable": unreachable,
    }
    return metadata, findings


def _scan_history_blobs(root: Path) -> tuple[list[Finding], int, bool]:
    findings: list[Finding] = []
    rev_result = _run_git(root, "rev-list", "--objects", "--all")
    if rev_result is None or rev_result.returncode != 0:
        return findings, 0, False
    oid_paths: dict[str, list[str]] = {}
    for line in rev_result.stdout.splitlines():
        parts = line.split(" ", 1)
        if len(parts) == 2:
            oid_paths.setdefault(parts[0], []).append(parts[1])
    if not oid_paths:
        return findings, 0, False

    check_input = "\n".join(oid_paths) + "\n"
    check_result = _run_git(root, "cat-file", "--batch-check", input_text=check_input)
    if check_result is None or check_result.returncode != 0:
        return findings, 0, False
    blobs: list[tuple[str, int]] = []
    for line in check_result.stdout.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[1] == "blob":
            size = int(parts[2])
            if 0 < size <= MAX_FILE_BYTES:
                blobs.append((parts[0], size))
    truncated = len(blobs) > MAX_HISTORY_BLOBS
    blobs = blobs[:MAX_HISTORY_BLOBS]
    if not blobs:
        return findings, 0, truncated

    batch_input = "\n".join(oid for oid, _ in blobs) + "\n"
    try:
        batch = subprocess.run(
            ["git", "-C", str(root), "cat-file", "--batch"],
            input=batch_input.encode("utf-8"),
            capture_output=True,
            timeout=120,
        )
    except (OSError, subprocess.SubprocessError):
        return findings, 0, truncated
    if batch.returncode != 0:
        return findings, 0, truncated

    output = batch.stdout
    position = 0
    scanned = 0
    for oid, expected_size in blobs:
        newline = output.find(b"\n", position)
        if newline < 0:
            break
        header = output[position:newline].decode("utf-8", errors="replace").split()
        position = newline + 1
        if len(header) < 3 or header[1] != "blob":
            continue
        size = int(header[2])
        data = output[position : position + size]
        position += size + 1
        if size != expected_size or b"\0" in data[:4096]:
            continue
        text = data.decode("utf-8", errors="replace")
        paths = oid_paths.get(oid, ["(unknown)"])
        path = paths[0]
        if len(paths) > 1:
            path = f"{path} (+{len(paths) - 1} paths)"
        findings.extend(scan_text(text, path, source="history"))
        scanned += 1
    return findings, scanned, truncated


def _license_check(root: Path) -> list[Finding]:
    names = ("LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "COPYING.md")
    if any((root / name).is_file() for name in names):
        return []
    return [
        Finding(
            "missing-license",
            "info",
            ".",
            None,
            "no root LICENSE file found; confirm an open-source license and package metadata",
            "",
            "license",
        )
    ]


def _dedupe(findings: list[Finding]) -> list[Finding]:
    result: list[Finding] = []
    seen: set[tuple[str, str, str]] = set()
    for finding in findings:
        key = (finding.rule, finding.path, finding.evidence)
        if key not in seen:
            seen.add(key)
            result.append(finding)
    return result


def audit_repository(path: str | Path = ".", *, scan_history: bool = True) -> dict[str, object]:
    """Run the open-source audit and return a JSON-serializable report."""
    requested = Path(path).expanduser().resolve()
    if not requested.exists():
        raise FileNotFoundError(f"path does not exist: {requested}")
    git_root = _git_repo_root(requested)
    root = git_root if git_root is not None else requested
    is_git = git_root is not None

    findings, scanned, skipped = _scan_worktree(root, is_git)
    ignored_findings, ignored = _check_ignored_and_symlinks(root, is_git)
    findings.extend(ignored_findings)

    metadata: dict[str, object] = {}
    history_scanned = 0
    history_truncated = False
    if is_git:
        metadata, git_findings = _git_metadata(root)
        findings.extend(git_findings)
        if scan_history:
            history_findings, history_scanned, history_truncated = _scan_history_blobs(root)
            findings.extend(history_findings)
    findings.extend(_license_check(root))

    deduped = _dedupe(findings)
    deduped.sort(
        key=lambda item: (
            -SEVERITY_ORDER[item.severity],
            item.path,
            item.line if item.line is not None else 0,
            item.rule,
        )
    )
    return {
        "root": str(root),
        "is_git": is_git,
        "files_scanned": scanned,
        "files_skipped": skipped,
        "ignored_entries": ignored,
        "history_blobs_scanned": history_scanned,
        "history_truncated": history_truncated,
        "git": metadata,
        "findings": [asdict(finding) for finding in deduped],
        "counts": {severity: sum(1 for f in deduped if f.severity == severity) for severity in SEVERITY_ORDER},
    }


def _format_report(report: dict[str, object]) -> str:
    lines: list[str] = ["open-source-audit 报告", f"范围：{report['root']}"]
    lines.append(
        f"文件扫描：{report['files_scanned']} 个（跳过二进制/大文件 {report['files_skipped']} 个）"
    )
    git = report.get("git")
    if isinstance(git, dict) and git:
        lines.append(
            f"Git：branch={git.get('branch') or '(detached)'} commits={git.get('commits')} "
            f"stashes={git.get('stashes')} unreachable={git.get('unreachable')}"
        )
        authors = git.get("authors")
        if isinstance(authors, list) and authors:
            lines.append("提交身份：")
            for author in authors:
                if not isinstance(author, dict):
                    continue
                names = ", ".join(str(name) for name in author.get("names", []))
                roles = ", ".join(str(role) for role in author.get("roles", []))
                lines.append(
                    f"  - {names} <{author.get('masked_email')}> [{roles}] ({author.get('count')} commits)"
                )
        remotes = git.get("remotes")
        if isinstance(remotes, list) and remotes:
            lines.append(f"远端：{', '.join(str(remote) for remote in remotes)}")
    if report.get("history_truncated"):
        lines.append(f"历史内容扫描已截断（上限 {MAX_HISTORY_BLOBS} 个 blob），请手工复查更大仓库。")
    counts = report["counts"]
    if isinstance(counts, dict):
        lines.append(
            "发现："
            + " ".join(f"{severity} {counts[severity]}" for severity in ("high", "medium", "low", "info"))
        )
    findings = report["findings"]
    if isinstance(findings, list):
        for item in findings:
            if not isinstance(item, dict):
                continue
            location = str(item.get("path", ""))
            if item.get("line"):
                location += f":{item['line']}"
            evidence = f"（{item['evidence']}）" if item.get("evidence") else ""
            lines.append(
                f"  [{item.get('severity')}] {item.get('rule')} {location} — {item.get('message')}{evidence}"
            )
    ignored = report.get("ignored_entries")
    if isinstance(ignored, list) and ignored:
        lines.append(
            f"忽略/本地路径：{len(ignored)} 项；不要直接压缩上传整个工作目录，优先使用 git push / git archive。"
        )
    high = counts.get("high", 0) if isinstance(counts, dict) else 0
    if high:
        lines.append("结论：存在高风险命中，修复或确认误报前不要公开。")
    else:
        lines.append("结论：未发现高风险命中；仍需按 checklist 人工复核文档、注释、样例数据与提交身份。")
    lines.append("未覆盖：二进制文件、超 1 MB 文件、base64/压缩内容，以及需要语义判断的文档与注释。")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("path", nargs="?", default=".", help="repository directory to audit")
    parser.add_argument("--no-history", action="store_true", help="skip git history content scan")
    parser.add_argument("--json", action="store_true", help="emit JSON report")
    parser.add_argument(
        "--fail-on",
        choices=("high", "medium", "low", "none"),
        default="high",
        help="exit 1 when findings at or above this severity exist (default: high)",
    )
    parser.add_argument("--quiet", action="store_true", help="print only the summary line")
    args = parser.parse_args(argv)
    try:
        report = audit_repository(args.path, scan_history=not args.no_history)
    except FileNotFoundError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if args.json:
        print(json.dumps(report, ensure_ascii=False, indent=2))
    elif args.quiet:
        counts = report["counts"]
        assert isinstance(counts, dict)
        print(
            f"open-source-audit: high={counts['high']} medium={counts['medium']} "
            f"low={counts['low']} info={counts['info']}"
        )
    else:
        print(_format_report(report))
    if args.fail_on == "none":
        return 0
    threshold = SEVERITY_ORDER[args.fail_on]
    findings = report["findings"]
    assert isinstance(findings, list)
    if any(isinstance(item, dict) and SEVERITY_ORDER[str(item.get("severity"))] >= threshold for item in findings):
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())