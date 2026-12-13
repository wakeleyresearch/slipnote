/*
 * HiBeams secret detector.
 *
 * Finds API keys, access tokens and private keys in captured text so the
 * extension can store a typed, redacted record instead of the raw value.
 *
 * Pure functions only: no chrome.*, no DOM, no network, no logging. The file
 * loads in the service worker through importScripts() and in Node through
 * require() for tests.
 *
 * Nothing returned from here contains a detected value. Findings carry the
 * rule, the kind, the provider, a suggested destination field and (from
 * detectSecrets only) the span in the scanned text.
 *
 * Provider prefixes and formats are adapted from the Gitleaks default
 * configuration (https://github.com/gitleaks/gitleaks, config/gitleaks.toml),
 * MIT licensed, Copyright (c) 2019 Zachary Rice; see THIRD_PARTY_NOTICES.md.
 * Rule ids match the Gitleaks rule they come from.
 *
 * This redacts highlighted prose; Gitleaks scans source code. Three
 * deliberate differences follow from that:
 * - A token ends where its own characters end. Gitleaks requires a quote,
 *   whitespace or ";" after most tokens; a highlighted key is as likely to be
 *   followed by ".", "," or ")".
 * - A match is widened over any further token characters (`tail`), so a token
 *   longer than the reference length leaves no remnant.
 * - A rule needs the provider prefix and a minimum run, not the exact length.
 *   The capture path saves a selection while it is still growing, so a token
 *   arrives cut short more often than whole. To keep that from matching
 *   ordinary identifiers, the part after the prefix must not read like words.
 *
 * Deliberate limits:
 * - Precision over recall. There is no entropy-only rule, so an unlabelled
 *   random string, including a fragment that starts in the middle of a key,
 *   is not flagged.
 * - Callers collapse whitespace before scanning, so a multi-line selection
 *   arrives as one line. Patterns are written to work on that form.
 */
(function (root, factory) {
  const api = factory();
  if (typeof module === "object" && module.exports) {
    module.exports = api;
  } else {
    root.HiBeamsSecrets = api;
  }
})(typeof self !== "undefined" ? self : globalThis, function () {
  "use strict";

  const CONFIDENCE_RANK = { high: 2, medium: 1 };

  function pattern(source, flags = "") {
    // d: match indices, so only the secret group is redacted. g: scan all.
    return new RegExp(source, `dg${flags}`);
  }

  /*
   * Provider rules.
   * - `regex` captures the secret in group 1 when the pattern has context
   *   around it; otherwise the whole match is the secret.
   * - `tail` is the token's own character set. The match is widened over it.
   * - `prefix` is the public part. What follows it must not read like words,
   *   and must contain a digit when `requireDigit` is set.
   * - `minEntropy` filters documentation examples such as ghp_xxxxxxxx.
   */
  const PROVIDER_RULES = [
    {
      id: "anthropic-admin-api-key",
      kind: "api_key",
      provider: "Anthropic",
      label: "Anthropic admin API key",
      field: "ANTHROPIC_ADMIN_API_KEY",
      keywords: ["sk-ant-admin01"],
      prefix: /^sk-ant-admin01-/,
      tail: /[a-zA-Z0-9_-]/,
      regex: pattern(String.raw`\b(sk-ant-admin01-[a-zA-Z0-9_\-]{8,})`)
    },
    {
      id: "anthropic-api-key",
      kind: "api_key",
      provider: "Anthropic",
      label: "Anthropic API key",
      field: "ANTHROPIC_API_KEY",
      keywords: ["sk-ant-api03"],
      prefix: /^sk-ant-api03-/,
      tail: /[a-zA-Z0-9_-]/,
      regex: pattern(String.raw`\b(sk-ant-api03-[a-zA-Z0-9_\-]{8,})`)
    },
    {
      // Project, service-account and admin keys by prefix; the older bare
      // "sk-" form only with its T3BlbkFJ marker, since "sk-" alone is common.
      id: "openai-api-key",
      kind: "api_key",
      provider: "OpenAI",
      label: "OpenAI API key",
      field: "OPENAI_API_KEY",
      keywords: ["sk-proj-", "sk-svcacct-", "sk-admin-", "t3blbkfj"],
      prefix: /^sk-(?:(?:proj|svcacct|admin)-)?/,
      requireDigit: true,
      minEntropy: 3,
      tail: /[a-zA-Z0-9_-]/,
      regex: pattern(
        String.raw`\b(sk-(?:proj|svcacct|admin)-[A-Za-z0-9_-]{16,}|sk-[a-zA-Z0-9]{20}T3BlbkFJ[a-zA-Z0-9]{20})`
      )
    },
    {
      // Fixed length by definition, so no tail and no shorter form: a longer
      // or shorter run is not a key id. The id alone is not the secret.
      id: "aws-access-token",
      kind: "access_key_id",
      provider: "AWS",
      label: "AWS access key ID",
      field: "AWS_ACCESS_KEY_ID",
      keywords: ["a3t", "akia", "asia", "abia", "acca"],
      minEntropy: 3,
      allow: /EXAMPLE$/,
      regex: pattern(String.raw`\b((?:A3T[A-Z0-9]|AKIA|ASIA|ABIA|ACCA)[A-Z2-7]{16})\b`)
    },
    {
      id: "github-pat",
      kind: "access_token",
      provider: "GitHub",
      label: "GitHub personal access token",
      field: "GITHUB_TOKEN",
      keywords: ["ghp_"],
      prefix: /^ghp_/,
      minEntropy: 3,
      tail: /[0-9a-zA-Z]/,
      regex: pattern(String.raw`ghp_[0-9a-zA-Z]{10,}`)
    },
    {
      id: "github-fine-grained-pat",
      kind: "access_token",
      provider: "GitHub",
      label: "GitHub fine-grained access token",
      field: "GITHUB_TOKEN",
      keywords: ["github_pat_"],
      prefix: /^github_pat_/,
      minEntropy: 3,
      tail: /\w/,
      regex: pattern(String.raw`github_pat_[0-9a-zA-Z]{10,}`)
    },
    {
      id: "github-oauth",
      kind: "access_token",
      provider: "GitHub",
      label: "GitHub OAuth token",
      field: "GITHUB_OAUTH_TOKEN",
      keywords: ["gho_"],
      prefix: /^gho_/,
      minEntropy: 3,
      tail: /[0-9a-zA-Z]/,
      regex: pattern(String.raw`gho_[0-9a-zA-Z]{10,}`)
    },
    {
      id: "github-app-token",
      kind: "access_token",
      provider: "GitHub",
      label: "GitHub App token",
      field: "GITHUB_APP_TOKEN",
      keywords: ["ghu_", "ghs_"],
      prefix: /^gh[us]_/,
      minEntropy: 3,
      tail: /[0-9a-zA-Z]/,
      regex: pattern(String.raw`(?:ghu|ghs)_[0-9a-zA-Z]{10,}`)
    },
    {
      id: "github-refresh-token",
      kind: "refresh_token",
      provider: "GitHub",
      label: "GitHub refresh token",
      field: "GITHUB_REFRESH_TOKEN",
      keywords: ["ghr_"],
      prefix: /^ghr_/,
      minEntropy: 3,
      tail: /[0-9a-zA-Z]/,
      regex: pattern(String.raw`ghr_[0-9a-zA-Z]{10,}`)
    },
    {
      // Covers Gitleaks' gitlab-pat and gitlab-pat-routable: the newer format
      // ends in ".<nine lowercase characters>", taken here in whole or part.
      id: "gitlab-pat",
      kind: "access_token",
      provider: "GitLab",
      label: "GitLab personal access token",
      field: "GITLAB_TOKEN",
      keywords: ["glpat-"],
      prefix: /^glpat-/,
      minEntropy: 3,
      tail: /[\w-]/,
      regex: pattern(String.raw`glpat-[\w-]{10,}(?:\.[0-9a-z]{1,9})?`)
    },
    {
      id: "slack-bot-token",
      kind: "access_token",
      provider: "Slack",
      label: "Slack bot token",
      field: "SLACK_BOT_TOKEN",
      keywords: ["xoxb"],
      minEntropy: 3,
      tail: /[a-zA-Z0-9-]/,
      regex: pattern(String.raw`xoxb-[0-9]{10,13}-[0-9]{10,13}[a-zA-Z0-9-]*`)
    },
    {
      id: "slack-user-token",
      kind: "access_token",
      provider: "Slack",
      label: "Slack user token",
      field: "SLACK_USER_TOKEN",
      keywords: ["xoxp-", "xoxe-"],
      minEntropy: 2,
      tail: /[a-zA-Z0-9-]/,
      regex: pattern(String.raw`xox[pe](?:-[0-9]{10,13}){3}-[a-zA-Z0-9-]+`)
    },
    {
      id: "slack-app-token",
      kind: "access_token",
      provider: "Slack",
      label: "Slack app token",
      field: "SLACK_APP_TOKEN",
      keywords: ["xapp"],
      minEntropy: 2,
      tail: /[a-zA-Z0-9]/,
      regex: pattern(String.raw`xapp-\d-[A-Z0-9]+-\d+-[a-z0-9]+`, "i")
    },
    {
      id: "slack-webhook-url",
      kind: "webhook_url",
      provider: "Slack",
      label: "Slack webhook URL",
      field: "SLACK_WEBHOOK_URL",
      keywords: ["hooks.slack.com"],
      tail: /[A-Za-z0-9+/]/,
      regex: pattern(
        String.raw`(?:https?://)?hooks\.slack\.com/(?:services|workflows|triggers)/[A-Za-z0-9+/]{8,}`
      )
    },
    {
      id: "stripe-access-token",
      kind: "api_key",
      provider: "Stripe",
      label: "Stripe API key",
      field: "STRIPE_API_KEY",
      keywords: ["sk_test", "sk_live", "sk_prod", "rk_test", "rk_live", "rk_prod"],
      prefix: /^[sr]k_(?:test|live|prod)_/,
      minEntropy: 2,
      tail: /[a-zA-Z0-9]/,
      regex: pattern(String.raw`\b((?:sk|rk)_(?:test|live|prod)_[a-zA-Z0-9]{10,})`)
    },
    {
      id: "gcp-api-key",
      kind: "api_key",
      provider: "Google",
      label: "Google API key",
      field: "GOOGLE_API_KEY",
      keywords: ["aiza"],
      prefix: /^AIza/,
      minEntropy: 3.5,
      tail: /[\w-]/,
      regex: pattern(String.raw`\b(AIza[\w-]{16,})`)
    },
    {
      id: "npm-access-token",
      kind: "access_token",
      provider: "npm",
      label: "npm access token",
      field: "NPM_TOKEN",
      keywords: ["npm_"],
      prefix: /^npm_/i,
      minEntropy: 2,
      tail: /[a-zA-Z0-9]/,
      regex: pattern(String.raw`\b(npm_[a-z0-9]{16,})`, "i")
    },
    {
      id: "pypi-upload-token",
      kind: "access_token",
      provider: "PyPI",
      label: "PyPI upload token",
      field: "PYPI_TOKEN",
      keywords: ["pypi-ageichlwas5vcmc"],
      prefix: /^pypi-AgEIcHlwaS5vcmc/,
      minEntropy: 3,
      tail: /[\w-]/,
      regex: pattern(String.raw`pypi-AgEIcHlwaS5vcmc[\w-]{8,}`)
    },
    {
      // SG.<id>.<secret>. The id may not contain a dot and the tail excludes
      // it, so "SG.example.com" does not match and a sentence's full stop
      // after the key is left alone.
      id: "sendgrid-api-token",
      kind: "api_key",
      provider: "SendGrid",
      label: "SendGrid API key",
      field: "SENDGRID_API_KEY",
      keywords: ["sg."],
      prefix: /^SG\./,
      minEntropy: 3,
      tail: /[a-zA-Z0-9=_-]/,
      regex: pattern(String.raw`\b(SG\.[a-zA-Z0-9=_-]{16,}(?:\.[a-zA-Z0-9=_-]+)?)`)
    },
    {
      id: "huggingface-access-token",
      kind: "access_token",
      provider: "Hugging Face",
      label: "Hugging Face access token",
      field: "HF_TOKEN",
      keywords: ["hf_"],
      prefix: /^hf_/,
      minEntropy: 2,
      tail: /[a-zA-Z]/,
      regex: pattern(String.raw`\b(hf_[a-zA-Z]{20,})`)
    },
    {
      id: "digitalocean-pat",
      kind: "access_token",
      provider: "DigitalOcean",
      label: "DigitalOcean access token",
      field: "DIGITALOCEAN_TOKEN",
      keywords: ["dop_v1_"],
      prefix: /^dop_v1_/,
      minEntropy: 3,
      tail: /[a-f0-9]/,
      regex: pattern(String.raw`\b(dop_v1_[a-f0-9]{16,})`)
    },
    {
      // Whole block when the END line is there. Otherwise the header and the
      // base64 that follows it: a first run of 24+ characters, further runs of
      // 16+, and a last shorter run if it is not a plain lowercase word.
      // Case-sensitive (PEM armour is upper case) so that last check works.
      id: "private-key",
      kind: "private_key",
      provider: "",
      label: "private key",
      field: "PRIVATE_KEY",
      keywords: ["-----begin"],
      regex: pattern(
        String.raw`-----BEGIN[ A-Z0-9_-]{0,100}PRIVATE KEY(?: BLOCK)?-----(?:[\s\S-]{64,}?KEY(?: BLOCK)?-----|\s?[A-Za-z0-9+/=]{24,}(?:\s[A-Za-z0-9+/=]{16,})*(?:\s(?=[a-z]*[A-Z0-9+/=])[A-Za-z0-9+/=]+)?)`
      )
    },
    {
      // The signature, and the dot before it, are optional so a token cut
      // short in the payload or the signature is still covered.
      id: "jwt",
      kind: "access_token",
      provider: "",
      label: "JSON Web Token",
      field: "JWT",
      confidence: "medium",
      keywords: ["ey"],
      minEntropy: 3,
      tail: /[a-zA-Z0-9/\\_=-]/,
      regex: pattern(
        String.raw`\b(ey[a-zA-Z0-9]{17,}\.ey[a-zA-Z0-9\/\\_-]{17,}(?:\.(?:[a-zA-Z0-9\/\\_-]{10,}={0,2})?)?)`
      )
    },
    {
      // Narrowed from Gitleaks' curl-auth-header: the header itself, with or
      // without curl around it, and a longer minimum value.
      id: "http-auth-header",
      kind: "access_token",
      provider: "",
      label: "authorization header value",
      field: "AUTHORIZATION",
      confidence: "medium",
      keywords: ["authorization"],
      minEntropy: 3,
      rejectPlaceholders: true,
      trimTrailingDots: true,
      regex: pattern(
        String.raw`\bAuthorization:[ \t]{0,5}(?:Bearer|Basic|(?:Api-)?Token)[ \t]{1,5}([\w=~@.+/-]{16,})`,
        "i"
      )
    }
  ];

  /*
   * Keyword assignment, simplified from Gitleaks' generic-api-key:
   * NAME=value / name: "value" where the name mentions a credential word and
   * the value looks machine-generated. Group 1 is the name, group 2 the value.
   *
   * Stricter than Gitleaks on the value, because a false positive here
   * removes a word from somebody's note. The value must be at least 16
   * characters, look generated (looksGenerated) and not read like words
   * (readsLikeWords). That keeps settings such as "aes256-gcm-hkdf-sha512"
   * and identifiers such as "getOAuth2TokenV1Handler" out.
   */
  const ASSIGNMENT_RULE = {
    id: "generic-api-key",
    kind: "credential",
    provider: "",
    label: "secret value",
    confidence: "medium",
    minEntropy: 3.5,
    // A hex string tops out at 4 bits per character, so 3.5 rejects many
    // genuinely random ones.
    minHexEntropy: 3,
    keywords: [
      "access", "api", "auth", "key", "credential", "creds", "passwd", "password", "secret", "token"
    ],
    regex: pattern(
      String.raw`(?<![\w.-])([\w.-]{0,50}?(?:access|auth|api|credential|creds|key|passw(?:or)?d|secret|token)[\w.-]{0,20})[\s'"]{0,3}(?:=>|:{1,3}=|\?=|=|:)[\x60'"\s=]{0,5}([\w.=+/-]{16,})`,
      "i"
    )
  };

  // How many times a letter must sit directly next to a digit in a generic
  // value. Random tokens switch often; version strings and names rarely do.
  const MIN_LETTER_DIGIT_SWITCHES = 3;
  // Or: one unbroken run of letters and digits at least this long.
  const MIN_GENERATED_RUN = 16;

  // Fifty of the most frequent English letter pairs. About half the pairs in
  // English words are in this set; about 7% of random letter pairs are.
  const COMMON_LETTER_PAIRS = new Set(
    ("th he in er an re on at en nd ti es or te of ed is it al ar st to nt ng se " +
      "ha as ou io le ve co me de hi ri ro ic ne ea ra ce li ch ll be ma si om ur").split(" ")
  );
  const MIN_PAIRS_TO_JUDGE = 8;
  const WORD_LIKE_SHARE = 0.3;
  const HEX_ONLY = /^[0-9a-f]+$/i;

  // Names that contain a credential word but are not credentials. Taken from
  // the Gitleaks generic-api-key allowlist; "author" is narrowed so that
  // "authorization" and "authority" are still checked.
  const NON_SECRET_NAME = new RegExp(
    [
      String.raw`access(?:ibility|or)`,
      String.raw`access[_.-]?id`,
      String.raw`random[_.-]?access`,
      String.raw`api[_.-]?(?:id|name|version)`,
      String.raw`author(?!i)`,
      String.raw`credentials?[_.-]?id`,
      String.raw`withCredentials`,
      String.raw`(?:bucket|foreign|hot|idx|natural|primary|pub(?:lic)?|schema|sequence)[_.-]?key`,
      String.raw`key[_.-]?(?:alias|board|code|frame|id|length|mesh|name|pair|press(?:ed)?|ring|selector|signature|size|stone|storetype|word|up|down|left|right)`,
      String.raw`key[_.-]?vault[_.-]?(?:id|name)`,
      String.raw`key(?:store|tab)[_.-]?(?:file|path)`,
      String.raw`keying`,
      String.raw`secret[_.-]?(?:length|name|size)`,
      String.raw`csrf[_.-]?token`,
      String.raw`(?:api|credentials|token)[_.-]?(?:endpoint|ur[il])`,
      String.raw`public[_.-]?token`,
      String.raw`(?:key|token)[_.-]?file`
    ].join("|"),
    "i"
  );

  // Values that are clearly not a real secret.
  const PLACEHOLDER_VALUE = /example|placeholder|changeme|redacted|dummy|sample|your[_-]?(?:api|access|auth|key|token|secret|password)|x{4,}|(.)\1{5,}/i;
  const ONLY_WORD_CHARS = /^[a-zA-Z_.-]+$/;
  const LITERAL_VALUE = /^(?:true|false|null|undefined|none)$/i;

  // Shortest thing any rule can match is longer than this.
  const MIN_SCAN_LENGTH = 12;

  // "NAME=" or "name: " directly before a provider token.
  const ASSIGNED_NAME_BEFORE = /([A-Za-z_][\w.-]{0,63})[\s'"]{0,3}(?:=>|:{1,3}=|\?=|=|:)[\x60'"\s=]{0,5}$/;

  const QUOTES = new Set(["\"", "'", "`"]);
  // How far to look for the closing quote of a quoted value.
  const MAX_QUOTED_VALUE = 512;

  function shannonEntropy(value) {
    if (!value) {
      return 0;
    }

    const counts = new Map();
    for (const char of value) {
      counts.set(char, (counts.get(char) || 0) + 1);
    }

    let entropy = 0;
    for (const count of counts.values()) {
      const p = count / value.length;
      entropy -= p * Math.log2(p);
    }
    return entropy;
  }

  function letterDigitSwitches(value) {
    return (value.match(/(?<=[a-zA-Z])\d|(?<=\d)[a-zA-Z]/g) || []).length;
  }

  // Structure of a generated token: letters and digits interleaved, or one
  // long unbroken run containing both.
  function looksGenerated(value) {
    if (letterDigitSwitches(value) >= MIN_LETTER_DIGIT_SWITCHES) {
      return true;
    }

    return value
      .split(/[^a-zA-Z0-9]+/)
      .some((run) => run.length >= MIN_GENERATED_RUN && /[a-zA-Z]/.test(run) && /\d/.test(run));
  }

  // True when the letters mostly form English-looking pairs, as they do in
  // identifiers such as getUserProfileV2Controller. Hex is never judged: its
  // six letters happen to form several common pairs.
  function readsLikeWords(value) {
    if (HEX_ONLY.test(value)) {
      return false;
    }

    let pairs = 0;
    let common = 0;
    for (const run of value.toLowerCase().split(/[^a-z]+/)) {
      for (let index = 0; index + 1 < run.length; index += 1) {
        pairs += 1;
        if (COMMON_LETTER_PAIRS.has(run.slice(index, index + 2))) {
          common += 1;
        }
      }
    }
    return pairs >= MIN_PAIRS_TO_JUDGE && common / pairs >= WORD_LIKE_SHARE;
  }

  function toFieldName(name) {
    return String(name || "")
      .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
      .replace(/[^A-Za-z0-9]+/g, "_")
      .replace(/^_+|_+$/g, "")
      .toUpperCase()
      .slice(0, 64);
  }

  function hasKeyword(lowerText, keywords) {
    return !keywords || keywords.some((keyword) => lowerText.includes(keyword));
  }

  // Widen a match over the rest of the token, so nothing of it is left behind.
  function extendOverTail(text, end, tail) {
    if (!tail) {
      return end;
    }

    let cursor = end;
    while (cursor < text.length && tail.test(text[cursor])) {
      cursor += 1;
    }
    return cursor;
  }

  // A value whose character set includes "." also swallows a sentence's full
  // stop. Give it back.
  function trimTrailingDots(text, start, end) {
    let cursor = end;
    while (cursor > start && text[cursor - 1] === ".") {
      cursor -= 1;
    }
    return cursor;
  }

  // A quoted value can hold characters outside the matched set, such as "!".
  // When the value opens with a quote, take everything up to the closing one.
  function extendToClosingQuote(text, start, end) {
    const quote = text[start - 1];
    if (!QUOTES.has(quote)) {
      return end;
    }

    const closing = text.indexOf(quote, end);
    return closing !== -1 && closing - start <= MAX_QUOTED_VALUE ? closing : end;
  }

  function collectProviderCandidates(text, lowerText, candidates) {
    for (const rule of PROVIDER_RULES) {
      if (!hasKeyword(lowerText, rule.keywords)) {
        continue;
      }

      rule.regex.lastIndex = 0;
      let match;
      while ((match = rule.regex.exec(text)) !== null) {
        const [start, matchEnd] = match.indices[1] || match.indices[0];
        let end = extendOverTail(text, matchEnd, rule.tail);
        if (rule.trimTrailingDots) {
          end = trimTrailingDots(text, start, end);
        }
        rule.regex.lastIndex = Math.max(rule.regex.lastIndex, end);

        const value = text.slice(start, end);
        if (rule.minEntropy && shannonEntropy(value) < rule.minEntropy) {
          continue;
        }
        if (rule.allow && rule.allow.test(value)) {
          continue;
        }
        if (rule.rejectPlaceholders && (PLACEHOLDER_VALUE.test(value) || ONLY_WORD_CHARS.test(value))) {
          continue;
        }
        if (rule.prefix) {
          const body = value.replace(rule.prefix, "");
          if (readsLikeWords(body) || (rule.requireDigit && !/\d/.test(body))) {
            continue;
          }
        }

        const finding = {
          rule: rule.id,
          kind: rule.kind,
          provider: rule.provider,
          label: rule.label,
          field: rule.field,
          confidence: rule.confidence || "high",
          start,
          end
        };

        const before = ASSIGNED_NAME_BEFORE.exec(text.slice(Math.max(0, start - 96), start));
        if (before) {
          finding.assignedName = before[1];
        }

        candidates.push(finding);
      }
    }
  }

  function collectAssignmentCandidates(text, lowerText, candidates) {
    const rule = ASSIGNMENT_RULE;
    if (!hasKeyword(lowerText, rule.keywords)) {
      return;
    }

    rule.regex.lastIndex = 0;
    let match;
    while ((match = rule.regex.exec(text)) !== null) {
      const name = match[1];
      const [start, matchEnd] = match.indices[2];
      const value = text.slice(start, trimTrailingDots(text, start, matchEnd));

      // Resume right after the name so "a_key=b_key=value" is not skipped.
      rule.regex.lastIndex = Math.max(match.indices[1][1], match.index + 1);

      if (
        NON_SECRET_NAME.test(name) ||
        ONLY_WORD_CHARS.test(value) ||
        LITERAL_VALUE.test(value) ||
        PLACEHOLDER_VALUE.test(value) ||
        !looksGenerated(value) ||
        readsLikeWords(value) ||
        shannonEntropy(value) < (HEX_ONLY.test(value) ? rule.minHexEntropy : rule.minEntropy)
      ) {
        continue;
      }

      const quotedEnd = extendToClosingQuote(text, start, matchEnd);
      candidates.push({
        rule: rule.id,
        kind: rule.kind,
        provider: rule.provider,
        label: rule.label,
        field: toFieldName(name) || "SECRET",
        confidence: rule.confidence,
        assignedName: name,
        start,
        end: quotedEnd > matchEnd ? quotedEnd : start + value.length
      });
    }
  }

  /**
   * Find secrets in `text`. Returns findings ordered by position, without
   * overlaps. A provider match wins over a keyword assignment at the same
   * place. No finding contains the secret value.
   */
  function detectSecrets(text) {
    if (typeof text !== "string" || text.length < MIN_SCAN_LENGTH) {
      return [];
    }

    const lowerText = text.toLowerCase();
    const candidates = [];
    collectProviderCandidates(text, lowerText, candidates);
    collectAssignmentCandidates(text, lowerText, candidates);

    candidates.sort((a, b) =>
      CONFIDENCE_RANK[b.confidence] - CONFIDENCE_RANK[a.confidence] ||
      (b.end - b.start) - (a.end - a.start) ||
      a.start - b.start
    );

    // Overlapping candidates are merged into the stronger one instead of
    // dropped, so the redacted span always covers everything any rule matched.
    const accepted = [];
    for (const candidate of candidates) {
      const overlapping = accepted.find((other) => candidate.start < other.end && other.start < candidate.end);
      if (overlapping) {
        overlapping.start = Math.min(overlapping.start, candidate.start);
        overlapping.end = Math.max(overlapping.end, candidate.end);
      } else {
        accepted.push({ ...candidate });
      }
    }

    // Widening can make two accepted findings overlap; fold those together too.
    accepted.sort((a, b) => a.start - b.start);
    const merged = [];
    for (const finding of accepted) {
      const previous = merged[merged.length - 1];
      if (previous && finding.start < previous.end) {
        previous.end = Math.max(previous.end, finding.end);
      } else {
        merged.push(finding);
      }
    }
    return merged;
  }

  function describeFinding(finding) {
    const { start, end, ...description } = finding;
    return description;
  }

  /**
   * Replace every detected secret in `text` with a labelled marker.
   * Returns the redacted text and the findings, without spans.
   */
  function redactSecrets(text) {
    const findings = detectSecrets(text);
    if (findings.length === 0) {
      return { text, findings: [] };
    }

    let redacted = "";
    let cursor = 0;
    for (const finding of findings) {
      redacted += `${text.slice(cursor, finding.start)}[redacted: ${finding.label}]`;
      cursor = finding.end;
    }
    redacted += text.slice(cursor);

    return { text: redacted, findings: findings.map(describeFinding) };
  }

  const NOTE_TEXT_FIELDS = ["text", "pageTitle"];

  /**
   * Apply redaction to a capture before it is stored or sent anywhere.
   *
   * A note without secrets is returned unchanged (same object). A note with
   * secrets comes back as a copy with the values redacted in `text` and
   * `pageTitle`, a `secrets` array describing each one, and `captureType`
   * set to "secret" for ordinary browser captures.
   */
  function guardNote(note) {
    if (!note || typeof note !== "object") {
      return { note, secretCount: 0 };
    }

    const redactedFields = {};
    const secrets = [];
    for (const key of NOTE_TEXT_FIELDS) {
      if (typeof note[key] !== "string" || !note[key]) {
        continue;
      }

      const result = redactSecrets(note[key]);
      if (result.findings.length === 0) {
        continue;
      }

      redactedFields[key] = result.text;
      for (const finding of result.findings) {
        secrets.push({ ...finding, foundIn: key });
      }
    }

    if (secrets.length === 0) {
      return { note, secretCount: 0 };
    }

    const isPlainCapture = !note.captureType || note.captureType === "browser";
    return {
      note: {
        ...note,
        ...redactedFields,
        captureType: isPlainCapture ? "secret" : note.captureType,
        secrets
      },
      secretCount: secrets.length
    };
  }

  return {
    detectSecrets,
    redactSecrets,
    guardNote,
    ruleIds: [...PROVIDER_RULES.map((rule) => rule.id), ASSIGNMENT_RULE.id]
  };
});
