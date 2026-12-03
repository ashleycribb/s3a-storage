//! Prompt 037: doc-drift tests for S3A-QL.
//!
//! The EBNF in `docs/s3a-ql-v1.md` is parsed by this test and driven against the REAL
//! `Lexer` and `Parser`, in both directions:
//!   * doc -> parser: sentences generated from the doc grammar must be accepted by the parser;
//!   * parser -> doc: a corpus of queries the parser accepts must be derivable from the doc grammar.
//! The corpus is tied to the AST with exhaustive `match` statements (no wildcard arms), so adding a
//! statement, condition or domain to the parser breaks this file until the corpus (and the doc) follow.
//! Examples in README.md (`s3a>` lines and `remote-query` strings) and in the spec's runnable
//! `sql` blocks must parse.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use s3a_engine::ql::{Condition, Lexer, Parser, S3AStatement, SiftDomain, Token};

// ----------------------------------------------------------------------------------------------
// Files
// ----------------------------------------------------------------------------------------------

fn repo_file(rel: &str) -> String {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.push("..");
    p.push("..");
    for part in rel.split('/') {
        p.push(part);
    }
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {}", p.display(), e))
}

fn ebnf_block(md: &str) -> String {
    let mut in_block = false;
    let mut out = String::new();
    for line in md.lines() {
        if !in_block {
            if line.trim_start().starts_with("```ebnf") {
                in_block = true;
            }
            continue;
        }
        if line.trim_start().starts_with("```") {
            return out;
        }
        out.push_str(line);
        out.push('\n');
    }
    panic!("docs/s3a-ql-v1.md has no closed ```ebnf block");
}

// ----------------------------------------------------------------------------------------------
// Real lexer + parser
// ----------------------------------------------------------------------------------------------

fn lex(src: &str) -> Result<Vec<Token>, String> {
    Lexer::new(src)
        .tokenize_all()
        .map_err(|e| format!("lex error: {e:?}"))
}

/// Parse `src` and require that the parser consumed ALL of it. `Parser::parse_statement` ignores
/// whatever follows the statement it recognised, so the statement is parsed twice from
/// `src src`: if the first parse stopped early, the second one starts mid-statement and fails.
fn parse(src: &str) -> Result<S3AStatement, String> {
    let mut toks = lex(src)?;
    assert_eq!(toks.pop(), Some(Token::Eof));
    let mut twice = toks.clone();
    twice.extend(toks);
    twice.push(Token::Eof);
    let mut parser = Parser::new(twice);
    let first = parser
        .parse_statement()
        .map_err(|e| format!("parse error: {e:?}"))?;
    let second = parser.parse_statement().map_err(|e| {
        format!("the parser stopped before the end of the statement (second parse of the repeated text failed: {e:?})")
    })?;
    if format!("{first:?}") != format!("{second:?}") {
        return Err("the parser stopped before the end of the statement (the repeated text parsed differently)".into());
    }
    Ok(first)
}

// ----------------------------------------------------------------------------------------------
// Mini EBNF
// ----------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Ex {
    Term(String),
    Nt(String),
    Opt(usize, Box<Ex>),
    Rep(usize, Box<Ex>),
    Seq(Vec<Ex>),
    Alt(usize, Vec<Ex>),
}

#[derive(Debug, Clone, PartialEq)]
enum G {
    Str(String),
    Id(String),
    Bar,
    LB,
    RB,
    LC,
    RC,
    LP,
    RP,
}

fn gtokens(body: &str) -> Vec<G> {
    let cs: Vec<char> = body.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '"' {
            let mut j = i + 1;
            let mut s = String::new();
            while j < cs.len() && cs[j] != '"' {
                s.push(cs[j]);
                j += 1;
            }
            assert!(j < cs.len(), "unterminated string in EBNF: {body}");
            out.push(G::Str(s));
            i = j + 1;
        } else if c == '|' {
            out.push(G::Bar);
            i += 1;
        } else if c == '[' {
            out.push(G::LB);
            i += 1;
        } else if c == ']' {
            out.push(G::RB);
            i += 1;
        } else if c == '{' {
            out.push(G::LC);
            i += 1;
        } else if c == '}' {
            out.push(G::RC);
            i += 1;
        } else if c == '(' {
            out.push(G::LP);
            i += 1;
        } else if c == ')' {
            out.push(G::RP);
            i += 1;
        } else if c.is_ascii_alphabetic() {
            let mut s = String::new();
            while i < cs.len() && cs[i].is_ascii_alphanumeric() {
                s.push(cs[i]);
                i += 1;
            }
            out.push(G::Id(s));
        } else {
            panic!("unexpected character {c:?} in EBNF body: {body}");
        }
    }
    out
}

struct GParser {
    t: Vec<G>,
    p: usize,
    next_id: usize,
}

impl GParser {
    fn alt(&mut self) -> Ex {
        let mut alts = vec![self.seq()];
        while self.p < self.t.len() && self.t[self.p] == G::Bar {
            self.p += 1;
            alts.push(self.seq());
        }
        if alts.len() == 1 {
            alts.pop().unwrap()
        } else {
            let id = self.next_id;
            self.next_id += 1;
            Ex::Alt(id, alts)
        }
    }

    fn expect(&mut self, g: G) {
        assert!(
            self.p < self.t.len() && self.t[self.p] == g,
            "EBNF: expected {g:?} at token {} of {:?}",
            self.p,
            self.t
        );
        self.p += 1;
    }

    fn seq(&mut self) -> Ex {
        let mut items = Vec::new();
        while self.p < self.t.len() {
            match self.t[self.p].clone() {
                G::Bar | G::RB | G::RC | G::RP => break,
                G::Str(s) => {
                    self.p += 1;
                    items.push(Ex::Term(s));
                }
                G::Id(s) => {
                    self.p += 1;
                    items.push(Ex::Nt(s));
                }
                G::LB => {
                    self.p += 1;
                    let e = self.alt();
                    self.expect(G::RB);
                    let id = self.next_id;
                    self.next_id += 1;
                    items.push(Ex::Opt(id, Box::new(e)));
                }
                G::LC => {
                    self.p += 1;
                    let e = self.alt();
                    self.expect(G::RC);
                    let id = self.next_id;
                    self.next_id += 1;
                    items.push(Ex::Rep(id, Box::new(e)));
                }
                G::LP => {
                    self.p += 1;
                    let e = self.alt();
                    self.expect(G::RP);
                    items.push(e);
                }
            }
        }
        assert!(!items.is_empty(), "EBNF: empty sequence in {:?}", self.t);
        if items.len() == 1 {
            items.pop().unwrap()
        } else {
            Ex::Seq(items)
        }
    }
}

type Decision = (usize, usize); // (choice-node id, which alternative / 1 = taken / 2 = twice)

struct Grammar {
    rules: BTreeMap<String, Ex>,
    cost: BTreeMap<String, usize>,
    reach: BTreeMap<String, BTreeSet<Decision>>,
}

const LEXICAL: [&str; 4] = ["Integer", "Float", "StringLiteral", "Identifier"];

fn load_grammar(block: &str) -> Grammar {
    let mut bodies: Vec<(String, String)> = Vec::new();
    for line in block.lines() {
        let starts_col0 = line.chars().next().map_or(false, |c| !c.is_whitespace());
        if starts_col0 && line.contains("::=") {
            let (name, rest) = line.split_once("::=").unwrap();
            bodies.push((name.trim().to_string(), rest.to_string()));
        } else if !line.trim().is_empty() {
            let last = bodies
                .last_mut()
                .expect("EBNF continuation line before any rule");
            last.1.push(' ');
            last.1.push_str(line);
        }
    }
    let mut gp = GParser {
        t: Vec::new(),
        p: 0,
        next_id: 0,
    };
    let mut rules = BTreeMap::new();
    for (name, body) in bodies {
        gp.t = gtokens(&body);
        gp.p = 0;
        let e = gp.alt();
        assert!(gp.p == gp.t.len(), "EBNF: trailing tokens in rule {name}");
        assert!(
            rules.insert(name.clone(), e).is_none(),
            "EBNF: rule {name} defined twice"
        );
    }
    let mut g = Grammar {
        rules,
        cost: BTreeMap::new(),
        reach: BTreeMap::new(),
    };
    g.analyse();
    g
}

fn own_decisions(ex: &Ex, out: &mut BTreeSet<Decision>, nts: &mut BTreeSet<String>) {
    match ex {
        Ex::Term(_) => {}
        Ex::Nt(n) => {
            nts.insert(n.clone());
        }
        Ex::Opt(id, e) => {
            out.insert((*id, 1));
            own_decisions(e, out, nts);
        }
        Ex::Rep(id, e) => {
            out.insert((*id, 1));
            out.insert((*id, 2));
            own_decisions(e, out, nts);
        }
        Ex::Seq(v) => v.iter().for_each(|x| own_decisions(x, out, nts)),
        Ex::Alt(id, v) => {
            for (k, x) in v.iter().enumerate() {
                out.insert((*id, k));
                own_decisions(x, out, nts);
            }
        }
    }
}

impl Grammar {
    fn is_lexical(n: &str) -> bool {
        LEXICAL.contains(&n)
    }

    fn analyse(&mut self) {
        // reachable decisions per rule (fixpoint through nonterminal references)
        let mut own: BTreeMap<String, (BTreeSet<Decision>, BTreeSet<String>)> = BTreeMap::new();
        for (n, e) in &self.rules {
            let mut d = BTreeSet::new();
            let mut nts = BTreeSet::new();
            own_decisions(e, &mut d, &mut nts);
            own.insert(n.clone(), (d, nts));
        }
        let mut reach: BTreeMap<String, BTreeSet<Decision>> = own
            .iter()
            .map(|(n, (d, _))| (n.clone(), d.clone()))
            .collect();
        loop {
            let mut changed = false;
            for (n, (_, nts)) in &own {
                for r in nts {
                    if let Some(rd) = reach.get(r).cloned() {
                        let mine = reach.get_mut(n).unwrap();
                        for x in rd {
                            changed |= mine.insert(x);
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        self.reach = reach;
        // cheapest word count per rule
        let big = usize::MAX / 4;
        let mut cost: BTreeMap<String, usize> =
            self.rules.keys().map(|n| (n.clone(), big)).collect();
        for _ in 0..200 {
            let mut changed = false;
            for (n, e) in &self.rules {
                let c = Self::cost_of(e, &cost);
                if c < cost[n] {
                    cost.insert(n.clone(), c);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        self.cost = cost;
    }

    fn cost_of(ex: &Ex, cost: &BTreeMap<String, usize>) -> usize {
        match ex {
            Ex::Term(_) => 1,
            Ex::Nt(n) => {
                if Self::is_lexical(n) {
                    1
                } else {
                    cost.get(n).copied().unwrap_or(usize::MAX / 4)
                }
            }
            Ex::Opt(..) | Ex::Rep(..) => 0,
            Ex::Seq(v) => v
                .iter()
                .map(|x| Self::cost_of(x, cost))
                .fold(0usize, |a, b| a.saturating_add(b)),
            Ex::Alt(_, v) => v.iter().map(|x| Self::cost_of(x, cost)).min().unwrap(),
        }
    }

    fn ex_reach(&self, ex: &Ex) -> BTreeSet<Decision> {
        let mut d = BTreeSet::new();
        let mut nts = BTreeSet::new();
        own_decisions(ex, &mut d, &mut nts);
        for n in nts {
            if let Some(r) = self.reach.get(&n) {
                d.extend(r.iter().copied());
            }
        }
        d
    }

    fn has(&self, ex: &Ex, t: Option<Decision>) -> bool {
        t.map_or(false, |t| self.ex_reach(ex).contains(&t))
    }

    /// Expand `ex` into words, following the cheapest alternative everywhere except where
    /// needed to reach `target`.
    fn gen(&self, ex: &Ex, target: Option<Decision>, out: &mut Vec<String>) {
        match ex {
            Ex::Term(s) => out.push(s.clone()),
            Ex::Nt(n) => match n.as_str() {
                "Integer" => out.push("1".into()),
                "Float" => out.push("1.5".into()),
                "StringLiteral" => out.push("\"a.s3a\"".into()),
                "Identifier" => out.push("ab".into()),
                "Coordinate" => {
                    let mut tmp = Vec::new();
                    self.gen(&self.rules[n], target, &mut tmp);
                    out.push(tmp.concat());
                }
                _ => {
                    let body = self
                        .rules
                        .get(n)
                        .unwrap_or_else(|| panic!("EBNF: undefined nonterminal {n}"));
                    self.gen(body, target, out)
                }
            },
            Ex::Seq(items) => {
                let mut used = false;
                for it in items {
                    if !used && self.has(it, target) {
                        used = true;
                        self.gen(it, target, out);
                    } else {
                        self.gen(it, None, out);
                    }
                }
            }
            Ex::Alt(id, alts) => {
                let pick = match target {
                    Some((tid, d)) if tid == *id => Some((d, None)),
                    Some(_) => alts
                        .iter()
                        .position(|a| self.has(a, target))
                        .map(|i| (i, target)),
                    None => None,
                };
                let (i, t) = pick.unwrap_or_else(|| {
                    let costs: Vec<usize> =
                        alts.iter().map(|a| Self::cost_of(a, &self.cost)).collect();
                    let min = *costs.iter().min().unwrap();
                    (costs.iter().position(|c| *c == min).unwrap(), None)
                });
                self.gen(&alts[i], t, out);
            }
            Ex::Opt(id, e) => {
                if target == Some((*id, 1)) {
                    self.gen(e, None, out);
                } else if self.has(e, target) {
                    self.gen(e, target, out);
                }
            }
            Ex::Rep(id, e) => {
                if target == Some((*id, 1)) {
                    self.gen(e, None, out);
                } else if target == Some((*id, 2)) {
                    self.gen(e, None, out);
                    self.gen(e, None, out);
                } else if self.has(e, target) {
                    self.gen(e, target, out);
                }
            }
        }
    }

    fn lexical_matches(n: &str, tok: &Token) -> bool {
        match (n, tok) {
            ("Integer", Token::Number(v)) => v.fract() == 0.0 && *v >= 0.0,
            ("Float", Token::Number(_)) => true,
            ("StringLiteral", Token::StringLiteral(_)) => true,
            ("Identifier", Token::Identifier(_)) => true,
            _ => false,
        }
    }

    /// All positions reachable after matching `ex` starting at `pos`.
    fn matches(&self, ex: &Ex, toks: &[Token], pos: usize) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        match ex {
            Ex::Term(s) => {
                let want =
                    lex(s).unwrap_or_else(|e| panic!("doc terminal {s:?} does not lex: {e}"));
                assert!(
                    want.len() == 2 && want[1] == Token::Eof,
                    "doc terminal {s:?} must lex to exactly one token, got {want:?}"
                );
                if pos < toks.len() && tok_eq(&toks[pos], &want[0]) {
                    out.insert(pos + 1);
                }
            }
            Ex::Nt(n) => {
                if Self::is_lexical(n) {
                    if pos < toks.len() && Self::lexical_matches(n, &toks[pos]) {
                        out.insert(pos + 1);
                    }
                } else if n == "Coordinate" {
                    if let Some(Token::Coordinate(c)) = toks.get(pos) {
                        if coordinate_shape(c) {
                            out.insert(pos + 1);
                        }
                    }
                } else {
                    let body = self
                        .rules
                        .get(n)
                        .unwrap_or_else(|| panic!("EBNF: undefined nonterminal {n}"));
                    out = self.matches(body, toks, pos);
                }
            }
            Ex::Seq(items) => {
                let mut cur: BTreeSet<usize> = [pos].into_iter().collect();
                for it in items {
                    let mut next = BTreeSet::new();
                    for p in &cur {
                        next.extend(self.matches(it, toks, *p));
                    }
                    cur = next;
                }
                out = cur;
            }
            Ex::Alt(_, alts) => {
                for a in alts {
                    out.extend(self.matches(a, toks, pos));
                }
            }
            Ex::Opt(_, e) => {
                out.insert(pos);
                out.extend(self.matches(e, toks, pos));
            }
            Ex::Rep(_, e) => {
                out.insert(pos);
                let mut frontier: BTreeSet<usize> = [pos].into_iter().collect();
                while !frontier.is_empty() {
                    let mut next = BTreeSet::new();
                    for p in &frontier {
                        for q in self.matches(e, toks, *p) {
                            if q > *p && out.insert(q) {
                                next.insert(q);
                            }
                        }
                    }
                    frontier = next;
                }
            }
        }
        out
    }

    fn derives(&self, start: &str, toks: &[Token]) -> bool {
        let body = &self.rules[start];
        self.matches(body, toks, 0).contains(&toks.len())
    }
}

fn tok_eq(a: &Token, b: &Token) -> bool {
    match (a, b) {
        (Token::Identifier(x), Token::Identifier(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    }
}

fn coordinate_shape(c: &str) -> bool {
    // L<digits>:T<digits>:R<digits>
    let parts: Vec<&str> = c.split(':').collect();
    parts.len() == 3
        && [("L", 0usize), ("T", 1), ("R", 2)].iter().all(|(p, i)| {
            let s = parts[*i];
            s.starts_with(p) && s.len() > 1 && s[1..].chars().all(|ch| ch.is_ascii_digit())
        })
}

fn doc_grammar() -> Grammar {
    load_grammar(&ebnf_block(&repo_file("docs/s3a-ql-v1.md")))
}

fn strip_eof(mut toks: Vec<Token>) -> Vec<Token> {
    assert_eq!(toks.pop(), Some(Token::Eof));
    toks
}

// ----------------------------------------------------------------------------------------------
// Tests: the grammar itself
// ----------------------------------------------------------------------------------------------

#[test]
fn doc_grammar_is_well_formed_and_fully_used() {
    let g = doc_grammar();
    assert!(
        g.rules.contains_key("Statement"),
        "doc grammar has no Statement rule"
    );
    // every referenced nonterminal is defined (or one of the four lexical classes)
    let mut referenced = BTreeSet::new();
    for e in g.rules.values() {
        let mut d = BTreeSet::new();
        own_decisions(e, &mut d, &mut referenced);
    }
    let undefined: Vec<&String> = referenced
        .iter()
        .filter(|n| !Grammar::is_lexical(n) && !g.rules.contains_key(*n))
        .collect();
    assert!(
        undefined.is_empty(),
        "doc grammar uses undefined nonterminals: {undefined:?}"
    );
    // every rule is reachable from Statement (no dead rules)
    let mut seen: BTreeSet<String> = ["Statement".to_string()].into_iter().collect();
    let mut stack = vec!["Statement".to_string()];
    while let Some(n) = stack.pop() {
        let mut d = BTreeSet::new();
        let mut nts = BTreeSet::new();
        own_decisions(&g.rules[&n], &mut d, &mut nts);
        for r in nts {
            if g.rules.contains_key(&r) && seen.insert(r.clone()) {
                stack.push(r);
            }
        }
    }
    let dead: Vec<&String> = g.rules.keys().filter(|n| !seen.contains(*n)).collect();
    assert!(
        dead.is_empty(),
        "doc grammar has rules unreachable from Statement: {dead:?}"
    );
    // Coordinate is lexed as one token; its rule must describe exactly that shape
    let mut words = Vec::new();
    g.gen(&Ex::Nt("Coordinate".into()), None, &mut words);
    assert_eq!(
        words,
        vec!["L1:T1:R1".to_string()],
        "Coordinate rule must glue to L<n>:T<n>:R<n>"
    );
}

// ----------------------------------------------------------------------------------------------
// doc -> parser
// ----------------------------------------------------------------------------------------------

#[test]
fn every_doc_grammar_sentence_is_accepted_by_the_parser() {
    let g = doc_grammar();
    let start = Ex::Nt("Statement".into());
    let start_reach = g.ex_reach(&start);
    let mut cases: Vec<(String, String)> = Vec::new(); // (what, sentence)
    let mut seen = BTreeSet::new();
    let mut base = Vec::new();
    g.gen(&start, None, &mut base);
    cases.push(("shortest sentence".into(), base.join(" ")));
    for d in &start_reach {
        let mut words = Vec::new();
        g.gen(&start, Some(*d), &mut words);
        let s = words.join(" ");
        if seen.insert(s.clone()) {
            cases.push((format!("decision {d:?}"), s));
        }
    }
    assert!(
        cases.len() >= 20,
        "doc grammar generated suspiciously few sentences: {}",
        cases.len()
    );
    let mut failures = Vec::new();
    for (what, s) in &cases {
        if let Err(e) = parse(s) {
            failures.push(format!("  [{what}] {s}\n      -> {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "the parser rejects {} of {} sentences that docs/s3a-ql-v1.md says are valid:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

// ----------------------------------------------------------------------------------------------
// parser -> doc
// ----------------------------------------------------------------------------------------------

const STATEMENT_KINDS: [&str; 9] = [
    "fetch",
    "sift",
    "insert",
    "delete",
    "compact",
    "fuse",
    "traverse",
    "neighbors",
    "path",
];
const CONDITION_KINDS: [&str; 12] = [
    "time_between",
    "sensor_id",
    "metric_id",
    "actor_id",
    "verb_id",
    "spatial_box_simplex",
    "gis_latitude",
    "gis_longitude",
    "gis_elevation",
    "similarity",
    "algebraic_compose",
    "block_height",
];
const DOMAIN_KINDS: [&str; 9] = [
    "telemetry",
    "embeddings",
    "kinematics",
    "gis_mesh",
    "da_commitments",
    "learning_activities",
    "human_lrs",
    "ai_traces",
    "academic_papers",
];

// No wildcard arms: a new AST variant stops this file compiling until the corpus follows.
fn statement_kind(s: &S3AStatement) -> &'static str {
    match s {
        S3AStatement::Fetch(_) => "fetch",
        S3AStatement::Sift(_) => "sift",
        S3AStatement::Insert(_) => "insert",
        S3AStatement::Delete(_) => "delete",
        S3AStatement::Compact(_) => "compact",
        S3AStatement::Fuse(_) => "fuse",
        S3AStatement::Traverse(_) => "traverse",
        S3AStatement::Neighbors(_) => "neighbors",
        S3AStatement::Path(_) => "path",
    }
}

fn condition_kind(c: &Condition) -> &'static str {
    match c {
        Condition::TimeBetween(..) => "time_between",
        Condition::SensorId(_) => "sensor_id",
        Condition::MetricId(_) => "metric_id",
        Condition::ActorId(_) => "actor_id",
        Condition::VerbId(_) => "verb_id",
        Condition::SpatialBoxSimplex { .. } => "spatial_box_simplex",
        Condition::GisLatitudeBetween(..) => "gis_latitude",
        Condition::GisLongitudeBetween(..) => "gis_longitude",
        Condition::GisElevationBetween(..) => "gis_elevation",
        Condition::Similarity { .. } => "similarity",
        Condition::AlgebraicCompose { .. } => "algebraic_compose",
        Condition::BlockHeightBetween(..) => "block_height",
    }
}

fn domain_kind(d: &SiftDomain) -> &'static str {
    match d {
        SiftDomain::Telemetry => "telemetry",
        SiftDomain::Embeddings => "embeddings",
        SiftDomain::Kinematics => "kinematics",
        SiftDomain::GisMesh => "gis_mesh",
        SiftDomain::DaCommitments => "da_commitments",
        SiftDomain::LearningActivities => "learning_activities",
        SiftDomain::HumanLrs => "human_lrs",
        SiftDomain::AiTraces => "ai_traces",
        SiftDomain::AcademicPapers => "academic_papers",
    }
}

/// Queries the parser accepts today, written the way the doc says they are written.
/// Graph statements always carry an archive path (prompt 033 makes the path mandatory).
const CORPUS: &[&str] = &[
    // FETCH and preambles
    "FETCH RECORD AT L0:T0:R12 FROM \"telemetry.s3a\";",
    "VERSION 1; FETCH RECORD AT L1:T2:R3 FROM x",
    "PRAGMA VERSION 1; SIFT TELEMETRY FROM x",
    // SIFT domains
    "SIFT TELEMETRY FROM \"f.s3a\"",
    "SIFT EMBEDDINGS FROM \"f.s3a\"",
    "SIFT KINEMATICS FROM \"f.s3a\"",
    "SIFT GIS_MESH FROM \"f.s3a\"",
    "SIFT DA_COMMITMENTS FROM \"f.s3a\"",
    "SIFT LEARNING_ACTIVITIES FROM \"f.s3a\"",
    "SIFT HUMAN_LRS FROM \"f.s3a\"",
    "SIFT AI_TRACES FROM \"f.s3a\"",
    "SIFT ACADEMIC_PAPERS FROM \"f.s3a\"",
    // SIFT conditions, one per kind
    "SIFT TELEMETRY FROM \"f.s3a\" WHERE TIME BETWEEN 1 AND 2",
    "SIFT TELEMETRY FROM \"f.s3a\" WHERE SENSOR_ID = 1",
    "SIFT TELEMETRY FROM \"f.s3a\" WHERE METRIC_ID = 2",
    "SIFT KINEMATICS FROM \"f.s3a\" WHERE ACTOR_ID = 3",
    "SIFT HUMAN_LRS FROM \"f.s3a\" WHERE VERB_ID = 4",
    "SIFT TELEMETRY FROM \"f.s3a\" WHERE SPATIAL_BOX IN SIMPLEX (MIN [0.0, 0.0, 0.0], MAX [1.0, 1.0, 1.0])",
    "SIFT GIS_MESH FROM \"f.s3a\" WHERE LATITUDE BETWEEN 1.5 AND 2.5",
    "SIFT GIS_MESH FROM \"f.s3a\" WHERE LONGITUDE BETWEEN 1.5 AND 2.5",
    "SIFT GIS_MESH FROM \"f.s3a\" WHERE ELEVATION BETWEEN 1.5 AND 2.5",
    "SIFT DA_COMMITMENTS FROM \"f.s3a\" WHERE BLOCK_HEIGHT BETWEEN 1 AND 2",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE SIMILARITY TO [1.0, 0.0] USING COSINE THRESHOLD 0.5",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE SIMILARITY TO [1.0, 0.0] USING DOT_PRODUCT THRESHOLD 0.5",
    // COMPOSE, on its own and combined
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE COMPOSE SIMILARITY TO [1.0, 0.0] WEIGHT 1.0",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE COMPOSE SIMILARITY TO [1.0] WEIGHT 1.0 AND SPATIAL_PROXIMITY [1.0, 2.0, 3.0] WEIGHT 0.5",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE COMPOSE SIMILARITY TO [1.0] WEIGHT 1.0 AND DECAY HALFLIFE 60.0 WEIGHT 0.5",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE COMPOSE SIMILARITY TO [1.0] WEIGHT 1.0 AND SPATIAL_PROXIMITY [1.0, 2.0, 3.0] WEIGHT 0.5 AND DECAY HALFLIFE 60.0 WEIGHT 0.5",
    "SIFT EMBEDDINGS FROM \"f.s3a\" WHERE TIME BETWEEN 1 AND 2 COMPOSE SIMILARITY TO [1.0] WEIGHT 1.0",
    // several conditions, LIMIT, lower case
    "SIFT TELEMETRY FROM \"f.s3a\" WHERE SENSOR_ID = 1 AND METRIC_ID = 2 AND TIME BETWEEN 1 AND 2 LIMIT 5",
    "sift telemetry from x where sensor_id = 1 limit 3",
    // INSERT / DELETE / COMPACT
    "INSERT TELEMETRY (1710892800, 10, 201, 98.6) INTO 'sensor.s3a'",
    "DELETE TELEMETRY WHERE SENSOR_ID = 1 AND METRIC_ID = 2 AND TIME = 3 FROM \"f.s3a\"",
    "DELETE TELEMETRY WHERE TIME = 3 AND METRIC_ID = 2 AND SENSOR_ID = 1 FROM \"f.s3a\"",
    "COMPACT ARCHIVE \"f.s3a\"",
    // FUSE
    "FUSE TILES FROM (\"a.s3a\") INTO \"o.s3a\"",
    "FUSE TILES FROM (\"a.s3a\", \"b.s3a\", c) INTO \"o.s3a\"",
    "FUSE TILES FROM (\"a.s3a\") INTO \"o.s3a\" WITH (PURGE_TOMBSTONES = TRUE, RESOLVE_VERSIONED_UPDATES = FALSE, RECALCULATE_SIMPLEX_HULLS = TRUE)",
    // graph statements
    "TRAVERSE FROM n1 DEPTH 2 IN \"g.s3a\"",
    "TRAVERSE FROM \"n 1\" VIA knows DEPTH 2 FROM \"g.s3a\"",
    "NEIGHBORS n1 FROM \"g.s3a\"",
    "NEIGHBORS \"n1\" IN g",
    "PATH a TO b FROM \"g.s3a\"",
    "PATH a TO b VIA e IN \"g.s3a\"",
];

#[test]
fn corpus_covers_every_ast_variant() {
    let mut stmts = BTreeSet::new();
    let mut conds = BTreeSet::new();
    let mut doms = BTreeSet::new();
    for q in CORPUS {
        let ast = parse(q)
            .unwrap_or_else(|e| panic!("corpus query is not accepted by the parser: {q}\n  {e}"));
        stmts.insert(statement_kind(&ast));
        if let S3AStatement::Sift(s) = &ast {
            doms.insert(domain_kind(&s.domain));
            for c in &s.conditions {
                conds.insert(condition_kind(c));
            }
        }
    }
    let want = |a: &[&'static str]| a.iter().copied().collect::<BTreeSet<_>>();
    assert_eq!(
        stmts,
        want(&STATEMENT_KINDS),
        "corpus must exercise every statement kind"
    );
    assert_eq!(
        conds,
        want(&CONDITION_KINDS),
        "corpus must exercise every condition kind"
    );
    assert_eq!(
        doms,
        want(&DOMAIN_KINDS),
        "corpus must exercise every SIFT domain"
    );
}

#[test]
fn every_parser_accepted_query_is_derivable_from_the_doc_grammar() {
    let g = doc_grammar();
    let mut failures = Vec::new();
    for q in CORPUS {
        let toks = strip_eof(lex(q).unwrap_or_else(|e| panic!("corpus lex failure {q}: {e}")));
        if !g.derives("Statement", &toks) {
            failures.push(format!("  {q}"));
        }
    }
    assert!(
        failures.is_empty(),
        "the parser accepts {} queries that the grammar in docs/s3a-ql-v1.md cannot derive:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Keywords the lexer accepts under more than one spelling. The token-level matcher cannot see
/// this (both spellings are the same token), so check the doc text and the lexer separately.
const ALIASES: [(&str, &str); 4] = [
    ("LEARNING_ACTIVITIES", "ACTIVITIES"),
    ("LEARNING_ACTIVITIES", "LRS"),
    ("AI_TRACES", "AI_TRACE_LOG"),
    ("ACADEMIC_PAPERS", "PAPERS"),
];

#[test]
fn keyword_aliases_accepted_by_the_lexer_are_written_in_the_grammar() {
    let block = ebnf_block(&repo_file("docs/s3a-ql-v1.md"));
    let quoted: BTreeSet<String> = gtokens(&block.replace("::=", " "))
        .into_iter()
        .filter_map(|t| if let G::Str(s) = t { Some(s) } else { None })
        .collect();
    for (primary, alias) in ALIASES {
        let a = lex(alias).unwrap();
        let p = lex(primary).unwrap();
        assert_eq!(a, p, "{alias} must lex like {primary}");
        assert!(
            quoted.contains(alias),
            "docs/s3a-ql-v1.md grammar must list the accepted spelling \"{alias}\" (alias of {primary})"
        );
    }
}

// ----------------------------------------------------------------------------------------------
// README and spec examples
// ----------------------------------------------------------------------------------------------

fn split_statements(block: &str) -> Vec<String> {
    // split on ';' outside quotes; a VERSION / PRAGMA VERSION preamble is joined to the next statement
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in block.chars() {
        match quote {
            Some(q) => {
                cur.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None => {
                if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    cur.push(ch);
                } else if ch == ';' {
                    parts.push(std::mem::take(&mut cur));
                } else {
                    cur.push(ch);
                }
            }
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur);
    }
    let mut out: Vec<String> = Vec::new();
    let mut pending = String::new();
    for p in parts {
        let t = p.trim();
        if t.is_empty() {
            continue;
        }
        let up = t.to_ascii_uppercase();
        if up.starts_with("VERSION ") || up.starts_with("PRAGMA ") {
            pending.push_str(t);
            pending.push_str("; ");
        } else {
            out.push(format!("{pending}{t}"));
            pending.clear();
        }
    }
    out
}

fn fenced_blocks(md: &str, lang: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in md.lines() {
        let t = line.trim_start();
        if let Some(buf) = cur.as_mut() {
            if t.starts_with("```") {
                out.push(cur.take().unwrap());
            } else {
                buf.push_str(line);
                buf.push('\n');
            }
        } else if t.starts_with("```") && t[3..].trim() == lang {
            cur = Some(String::new());
        }
    }
    out
}

/// Every `s3a> ...;` line and every quoted `remote-query "..."` argument in README.md.
fn readme_queries() -> Vec<String> {
    let md = repo_file("README.md");
    let mut qs = Vec::new();
    for line in md.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("s3a> ") {
            qs.extend(split_statements(rest));
        }
        if let Some(i) = t.find("remote-query \"") {
            let rest = &t[i + "remote-query \"".len()..];
            let end = rest
                .find("\" ")
                .or_else(|| rest.rfind('"'))
                .expect("unterminated remote-query string");
            qs.extend(split_statements(&rest[..end]));
        }
    }
    qs
}

#[test]
fn readme_query_examples_parse() {
    let qs = readme_queries();
    assert!(
        qs.len() >= 4,
        "expected README.md to show at least 4 S3A-QL examples, found {}: {qs:?}",
        qs.len()
    );
    let failures: Vec<String> = qs
        .iter()
        .filter_map(|q| parse(q).err().map(|e| format!("  {q}\n      -> {e}")))
        .collect();
    assert!(
        failures.is_empty(),
        "README.md shows S3A-QL the parser rejects ({} of {}):\n{}",
        failures.len(),
        qs.len(),
        failures.join("\n")
    );
}

/// Control: the runnable ```sql examples in the spec parse today and must keep parsing.
/// Blocks that contain `<placeholders>` are syntax templates, not runnable examples.
#[test]
fn spec_runnable_sql_examples_parse() {
    let md = repo_file("docs/s3a-ql-v1.md");
    let mut stmts = Vec::new();
    for b in fenced_blocks(&md, "sql") {
        if b.contains('<') {
            continue;
        }
        stmts.extend(split_statements(&b));
    }
    assert!(
        stmts.len() >= 5,
        "expected at least 5 runnable spec examples, found {}",
        stmts.len()
    );
    let failures: Vec<String> = stmts
        .iter()
        .filter_map(|q| parse(q).err().map(|e| format!("  {q}\n      -> {e}")))
        .collect();
    assert!(
        failures.is_empty(),
        "spec examples the parser rejects:\n{}",
        failures.join("\n")
    );
}

/// Ashley decided (2026-12-02): `S3A_QL_MANUAL.md` must not carry a second grammar.
/// The frozen grammar lives only in `docs/s3a-ql-v1.md`; the manual links there.
fn links_to_ql_spec(md: &str) -> bool {
    for needle in [
        "](docs/s3a-ql-v1.md)",
        "](./docs/s3a-ql-v1.md)",
        "](docs/s3a-ql-v1.md#",
        "](./docs/s3a-ql-v1.md#",
    ] {
        if md.contains(needle) {
            return true;
        }
    }
    false
}

#[test]
fn s3a_ql_manual_has_no_second_grammar_and_links_to_the_spec() {
    let md = repo_file("S3A_QL_MANUAL.md");
    let productions: Vec<&str> = md.lines().filter(|l| l.contains("::=")).collect();
    assert!(
        productions.is_empty(),
        "S3A_QL_MANUAL.md still contains a grammar ({} line(s) with `::=`). \
         Delete that grammar and link to docs/s3a-ql-v1.md. Found:\n{}",
        productions.len(),
        productions.join("\n")
    );
    assert!(
        !md.contains("```ebnf"),
        "S3A_QL_MANUAL.md still has a fenced ebnf block; the only grammar belongs in docs/s3a-ql-v1.md"
    );
    assert!(
        links_to_ql_spec(&md),
        "S3A_QL_MANUAL.md must contain a markdown link to docs/s3a-ql-v1.md (repo-relative), \
         e.g. [docs/s3a-ql-v1.md](docs/s3a-ql-v1.md)"
    );
}
