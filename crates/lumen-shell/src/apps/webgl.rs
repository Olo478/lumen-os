//! Программный WebGL 1 (подмножество) для браузера Lumen.
//!
//! Поддерживаются: шейдеры вершин/фрагментов на GLSL (выражения, vec2/3/4, mat4,
//! varying, uniform), буферы ARRAY/ELEMENT, drawArrays/drawElements (треугольники,
//! полосы, веер, линии, точки), отсечение по пирамиде видимости, z-буфер,
//! clear/viewport. Растеризация на ЦП в буфер canvas (0x00RRGGBB).

use std::collections::HashMap;

pub const FRAGMENT_SHADER: u32 = 0x8B30;
pub const VERTEX_SHADER: u32 = 0x8B31;
pub const ARRAY_BUFFER: u32 = 0x8892;
pub const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;

// ---------------------------------------------------------------- значения GL --

#[derive(Clone, Debug)]
pub enum GVal {
    /// Вектор из n компонент (n = 1..4).
    V([f32; 4], u8),
    /// Матрица 4×4, по столбцам.
    M([f32; 16]),
}

fn v1(x: f32) -> GVal {
    GVal::V([x, 0.0, 0.0, 0.0], 1)
}

fn ident4() -> [f32; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
}

impl GVal {
    fn comps(&self) -> usize {
        match self {
            GVal::V(_, n) => *n as usize,
            GVal::M(_) => 16,
        }
    }
    fn v4(&self) -> [f32; 4] {
        match self {
            GVal::V(v, _) => *v,
            GVal::M(m) => [m[0], m[5], m[10], m[15]],
        }
    }
    fn scalar(&self) -> f32 {
        match self {
            GVal::V(v, _) => v[0],
            GVal::M(m) => m[0],
        }
    }
}

fn mat_mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    // a*b в нотации «столбец*4+строка»
    let mut out = [0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k * 4 + r] * b[c * 4 + k];
            }
            out[c * 4 + r] = s;
        }
    }
    out
}

fn mat_vec(m: &[f32; 16], v: &[f32; 4]) -> [f32; 4] {
    let mut out = [0f32; 4];
    for r in 0..4 {
        out[r] = m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r] * v[3];
    }
    out
}

fn vec_mat(v: &[f32; 4], m: &[f32; 16]) -> [f32; 4] {
    let mut out = [0f32; 4];
    for c in 0..4 {
        out[c] = v[0] * m[c * 4] + v[1] * m[c * 4 + 1] + v[2] * m[c * 4 + 2] + v[3] * m[c * 4 + 3];
    }
    out
}

fn bin_op(op: char, a: &GVal, b: &GVal) -> GVal {
    match (a, b) {
        (GVal::M(ma), GVal::M(mb)) => match op {
            '*' => GVal::M(mat_mul(ma, mb)),
            '+' => GVal::M(std::array::from_fn(|i| ma[i] + mb[i])),
            '-' => GVal::M(std::array::from_fn(|i| ma[i] - mb[i])),
            _ => GVal::M(*ma),
        },
        (GVal::M(m), GVal::V(v, _)) => {
            let mut vv = *v;
            if b.comps() == 1 {
                vv = [vv[0], vv[0], vv[0], 1.0];
            }
            GVal::V(mat_vec(m, &vv), 4)
        }
        (GVal::V(v, _), GVal::M(m)) => {
            let mut vv = *v;
            if a.comps() == 1 {
                vv = [vv[0], vv[0], vv[0], 1.0];
            }
            GVal::V(vec_mat(&vv, m), 4)
        }
        _ => {
            let av = a.v4();
            let bv = b.v4();
            let an = a.comps().clamp(1, 4);
            let bn = b.comps().clamp(1, 4);
            let n = an.max(bn);
            let mut out = [0f32; 4];
            for i in 0..n {
                let x = if an == 1 { av[0] } else { av[i] };
                let y = if bn == 1 { bv[0] } else { bv[i] };
                out[i] = match op {
                    '+' => x + y,
                    '-' => x - y,
                    '*' => x * y,
                    '/' => x / y,
                    _ => 0.0,
                };
            }
            GVal::V(out, n as u8)
        }
    }
}

fn swizzle_index(c: char) -> Option<usize> {
    match c {
        'x' | 'r' | 's' => Some(0),
        'y' | 'g' | 't' => Some(1),
        'z' | 'b' | 'p' => Some(2),
        'w' | 'a' | 'q' => Some(3),
        _ => None,
    }
}

fn swizzle_get(val: &GVal, sw: &str) -> GVal {
    let v = val.v4();
    let mut out = [0f32; 4];
    let mut n = 0usize;
    for ch in sw.chars() {
        if let Some(i) = swizzle_index(ch) {
            if n < 4 {
                out[n] = v[i];
                n += 1;
            }
        }
    }
    GVal::V(out, n.clamp(1, 4) as u8)
}

fn swizzle_set(cur: &GVal, sw: &str, val: &GVal) -> GVal {
    let mut v = cur.v4();
    let src = val.v4();
    let mut k = 0usize;
    for ch in sw.chars() {
        if let Some(i) = swizzle_index(ch) {
            if k < 4 && k < val.comps() {
                v[i] = src[k];
                k += 1;
            }
        }
    }
    GVal::V(v, cur.comps().clamp(1, 4) as u8)
}

fn is_ctor(name: &str) -> bool {
    matches!(
        name,
        "float" | "int" | "bool" | "vec2" | "vec3" | "vec4" | "mat2" | "mat3" | "mat4"
    )
}

fn construct(name: &str, args: &[GVal]) -> GVal {
    match name {
        "float" => v1(args.first().map(|a| a.scalar()).unwrap_or(0.0)),
        "int" | "bool" => v1(args.first().map(|a| a.scalar().trunc()).unwrap_or(0.0)),
        "vec2" | "vec3" | "vec4" => {
            let n: usize = match name {
                "vec2" => 2,
                "vec3" => 3,
                _ => 4,
            };
            let mut out = [0f32; 4];
            if args.len() == 1 && args[0].comps() == 1 {
                let s = args[0].scalar();
                for i in 0..n {
                    out[i] = s;
                }
                return GVal::V(out, n as u8);
            }
            let mut k = 0usize;
            for a in args {
                match a {
                    GVal::V(v, an) => {
                        for i in 0..(*an as usize) {
                            if k < n {
                                out[k] = v[i];
                                k += 1;
                            }
                        }
                    }
                    GVal::M(m) => {
                        for i in 0..4 {
                            if k < n {
                                out[k] = m[i * 4 + i];
                                k += 1;
                            }
                        }
                    }
                }
            }
            GVal::V(out, n as u8)
        }
        "mat4" => {
            if args.is_empty() {
                GVal::M(ident4())
            } else if args.len() == 1 && args[0].comps() == 1 {
                let s = args[0].scalar();
                let mut m = [0f32; 16];
                m[0] = s;
                m[5] = s;
                m[10] = s;
                m[15] = s;
                GVal::M(m)
            } else {
                let mut m = [0f32; 16];
                let mut k = 0;
                for a in args {
                    if let GVal::V(v, n) = a {
                        for i in 0..(*n as usize) {
                            if k < 16 {
                                m[k] = v[i];
                                k += 1;
                            }
                        }
                    }
                }
                GVal::M(m)
            }
        }
        "mat3" | "mat2" => GVal::M(ident4()),
        _ => v1(0.0),
    }
}

fn map1(a: &GVal, f: impl Fn(f32) -> f32) -> GVal {
    let mut v = a.v4();
    let n = a.comps().clamp(1, 4);
    for i in 0..n {
        v[i] = f(v[i]);
    }
    GVal::V(v, n as u8)
}

fn map2(a: &GVal, b: &GVal, f: impl Fn(f32, f32) -> f32) -> GVal {
    let av = a.v4();
    let bv = b.v4();
    let an = a.comps().clamp(1, 4);
    let bn = b.comps().clamp(1, 4);
    let n = an.max(bn);
    let mut out = [0f32; 4];
    for i in 0..n {
        let x = if an == 1 { av[0] } else { av[i] };
        let y = if bn == 1 { bv[0] } else { bv[i] };
        out[i] = f(x, y);
    }
    GVal::V(out, n as u8)
}

fn call_func(name: &str, args: &[GVal]) -> GVal {
    let a0 = args.first().cloned().unwrap_or_else(|| v1(0.0));
    match name {
        "sin" => map1(&a0, f32::sin),
        "cos" => map1(&a0, f32::cos),
        "tan" => map1(&a0, f32::tan),
        "asin" => map1(&a0, f32::asin),
        "acos" => map1(&a0, f32::acos),
        "abs" => map1(&a0, f32::abs),
        "floor" => map1(&a0, f32::floor),
        "ceil" => map1(&a0, f32::ceil),
        "fract" => map1(&a0, |x| x - x.floor()),
        "sqrt" => map1(&a0, f32::sqrt),
        "inversesqrt" => map1(&a0, |x| 1.0 / x.sqrt()),
        "sign" => map1(&a0, |x| if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 }),
        "exp" => map1(&a0, f32::exp),
        "log" => map1(&a0, f32::ln),
        "exp2" => map1(&a0, f32::exp2),
        "log2" => map1(&a0, f32::log2),
        "radians" => map1(&a0, f32::to_radians),
        "degrees" => map1(&a0, f32::to_degrees),
        "pow" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(1.0));
            map2(&a0, &b, |x, y| x.powf(y))
        }
        "min" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            map2(&a0, &b, f32::min)
        }
        "max" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            map2(&a0, &b, f32::max)
        }
        "mod" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(1.0));
            map2(&a0, &b, |x, y| if y.abs() > 1e-12 { x - y * (x / y).floor() } else { 0.0 })
        }
        "step" => {
            let edge = a0.scalar();
            let x = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            map1(&x, |v| if v >= edge { 1.0 } else { 0.0 })
        }
        "atan" => {
            if args.len() >= 2 {
                map2(&a0, &args[1], |y, x| y.atan2(x))
            } else {
                map1(&a0, f32::atan)
            }
        }
        "mix" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let t = args.get(2).cloned().unwrap_or_else(|| v1(0.5));
            let tv = t.v4();
            let tn = t.comps().clamp(1, 4);
            let av = a0.v4();
            let bv = b.v4();
            let an = a0.comps().clamp(1, 4);
            let bn = b.comps().clamp(1, 4);
            let n = an.max(bn).max(tn);
            let mut out = [0f32; 4];
            for i in 0..n {
                let x = if an == 1 { av[0] } else { av[i] };
                let y = if bn == 1 { bv[0] } else { bv[i] };
                let w = if tn == 1 { tv[0] } else { tv[i] };
                out[i] = x + (y - x) * w;
            }
            GVal::V(out, n as u8)
        }
        "clamp" => {
            let lo = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let hi = args.get(2).cloned().unwrap_or_else(|| v1(1.0));
            let x = map2(&a0, &lo, f32::max);
            map2(&x, &hi, f32::min)
        }
        "dot" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let av = a0.v4();
            let bv = b.v4();
            let n = a0.comps().max(b.comps()).clamp(1, 4);
            let mut s = 0.0;
            for i in 0..n {
                s += av[i] * bv[i];
            }
            v1(s)
        }
        "cross" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let a = a0.v4();
            let bb = b.v4();
            GVal::V(
                [a[1] * bb[2] - a[2] * bb[1], a[2] * bb[0] - a[0] * bb[2], a[0] * bb[1] - a[1] * bb[0], 0.0],
                3,
            )
        }
        "length" => {
            let v = a0.v4();
            let n = a0.comps().clamp(1, 4);
            let mut s = 0.0;
            for i in 0..n {
                s += v[i] * v[i];
            }
            v1(s.sqrt())
        }
        "distance" => {
            let b = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let d = bin_op('-', &a0, &b);
            call_func("length", &[d])
        }
        "normalize" => {
            let l = call_func("length", &[a0.clone()]).scalar();
            if l > 1e-9 {
                map1(&a0, |x| x / l)
            } else {
                a0
            }
        }
        "reflect" => {
            let nrm = args.get(1).cloned().unwrap_or_else(|| v1(0.0));
            let d = call_func("dot", &[nrm.clone(), a0.clone()]).scalar();
            let two = bin_op('*', &nrm, &v1(2.0 * d));
            bin_op('-', &a0, &two)
        }
        "smoothstep" => {
            let e0 = a0.scalar();
            let e1 = args.get(1).map(|a| a.scalar()).unwrap_or(1.0);
            let x = args.get(2).cloned().unwrap_or_else(|| v1(0.0));
            map1(&x, |v| {
                let t = if (e1 - e0).abs() > 1e-12 { ((v - e0) / (e1 - e0)).clamp(0.0, 1.0) } else { 0.0 };
                t * t * (3.0 - 2.0 * t)
            })
        }
        _ => v1(0.0),
    }
}

// ---------------------------------------------------------------- выражения --

#[derive(Clone, Debug)]
enum Expr {
    Num(f32),
    Var(String),
    Swz(Box<Expr>, String),
    Call(String, Vec<Expr>),
    Neg(Box<Expr>),
    Bin(char, Box<Expr>, Box<Expr>),
}

fn lex_glsl(src: &str) -> Vec<String> {
    let b: Vec<char> = src.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) {
            let s = i;
            i += 1;
            while i < b.len() {
                let d = b[i];
                if d.is_ascii_digit() || d == '.' {
                    i += 1;
                } else if (d == 'e' || d == 'E') && i + 1 < b.len() && (b[i + 1] == '+' || b[i + 1] == '-') {
                    i += 2;
                } else {
                    break;
                }
            }
            let mut t: String = b[s..i].iter().collect();
            if t.ends_with('.') {
                t.push('0');
            }
            out.push(t);
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push(b[s..i].iter().collect());
            continue;
        }
        out.push(c.to_string());
        i += 1;
    }
    out
}

struct ExprParser {
    t: Vec<String>,
    i: usize,
}

impl ExprParser {
    fn peek(&self) -> &str {
        self.t.get(self.i).map(|s| s.as_str()).unwrap_or("")
    }
    fn eat(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expr(&mut self) -> Expr {
        let mut left = self.term();
        while self.peek() == "+" || self.peek() == "-" {
            let op = self.peek().chars().next().unwrap_or('+');
            self.i += 1;
            let right = self.term();
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        left
    }
    fn term(&mut self) -> Expr {
        let mut left = self.unary();
        while self.peek() == "*" || self.peek() == "/" {
            let op = self.peek().chars().next().unwrap_or('*');
            self.i += 1;
            let right = self.unary();
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        left
    }
    fn unary(&mut self) -> Expr {
        if self.eat("-") {
            Expr::Neg(Box::new(self.unary()))
        } else if self.eat("+") {
            self.unary()
        } else {
            self.postfix()
        }
    }
    fn postfix(&mut self) -> Expr {
        let mut base = self.primary();
        while self.eat(".") {
            let sw = self.t.get(self.i).cloned().unwrap_or_default();
            self.i += 1;
            base = Expr::Swz(Box::new(base), sw);
        }
        base
    }
    fn primary(&mut self) -> Expr {
        if self.eat("(") {
            let e = self.expr();
            self.eat(")");
            return e;
        }
        let tok = self.t.get(self.i).cloned().unwrap_or_default();
        self.i += 1;
        if tok.is_empty() {
            return Expr::Num(0.0);
        }
        let first = tok.chars().next().unwrap_or(' ');
        if first.is_ascii_digit() || first == '.' {
            let x = tok.trim_end_matches('f').parse::<f32>().unwrap_or(0.0);
            return Expr::Num(x);
        }
        if self.eat("(") {
            let mut args = Vec::new();
            if !self.eat(")") {
                loop {
                    args.push(self.expr());
                    if self.eat(",") {
                        continue;
                    }
                    self.eat(")");
                    break;
                }
            }
            return Expr::Call(tok, args);
        }
        Expr::Var(tok)
    }
}

fn parse_expr_toks(toks: &[String]) -> Expr {
    let mut p = ExprParser { t: toks.to_vec(), i: 0 };
    p.expr()
}

fn parse_expr_str(s: &str) -> Expr {
    parse_expr_toks(&lex_glsl(s))
}

// ---------------------------------------------------------------- шейдеры --

#[derive(Clone, Debug)]
struct Step {
    target: String,
    swz: Option<String>,
    expr: Expr,
}

#[derive(Clone, Default)]
struct GlCode {
    attribs: Vec<(String, u8)>,
    uniforms: Vec<(String, u8)>,
    varyings: Vec<(String, u8)>,
    consts: Vec<(String, GVal)>,
    steps: Vec<Step>,
}

fn type_size(t: &str) -> Option<u8> {
    match t {
        "float" | "int" | "bool" => Some(1),
        "vec2" => Some(2),
        "vec3" => Some(3),
        "vec4" => Some(4),
        "mat4" => Some(16),
        _ => None,
    }
}

fn strip_comments(src: &str) -> String {
    let b: Vec<char> = src.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == '/' && i + 1 < b.len() && b[i + 1] == '/' {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if b[i] == '/' && i + 1 < b.len() && b[i + 1] == '*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// Делит строку по разделителю на верхнем уровне вложенности скобок {}()[].
fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        if ch == '(' || ch == '[' || ch == '{' {
            depth += 1;
        } else if ch == ')' || ch == ']' || ch == '}' {
            depth -= 1;
        }
        if ch == sep && depth <= 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

fn limit_name(s: &str) -> String {
    s.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

fn parse_decls(head: &str, code: &mut GlCode, vertex: bool) {
    for raw in split_top(head, ';') {
        let s = raw.trim();
        if s.is_empty() || s.starts_with("precision") || s.starts_with("layout") {
            continue;
        }
        let (kind, rest) = if s.starts_with("attribute ") {
            ("attribute", &s["attribute ".len()..])
        } else if s.starts_with("uniform ") {
            ("uniform", &s["uniform ".len()..])
        } else if s.starts_with("varying ") {
            ("varying", &s["varying ".len()..])
        } else if s.starts_with("const ") {
            ("const", &s["const ".len()..])
        } else if s.starts_with("in ") {
            if vertex {
                ("attribute", &s[3..])
            } else {
                ("varying", &s[3..])
            }
        } else if s.starts_with("out ") && vertex {
            ("varying", &s[4..])
        } else {
            continue;
        };
        let rest = rest.trim();
        let ty = rest.split_whitespace().next().unwrap_or("");
        let size = match type_size(ty) {
            Some(n) => n,
            None => continue,
        };
        let after = rest[ty.len()..].trim();
        let (name_part, init) = match after.split_once('=') {
            Some((n, e)) => (n.trim(), Some(e.trim())),
            None => (after, None),
        };
        let name = limit_name(name_part);
        if name.is_empty() {
            continue;
        }
        match kind {
            "attribute" => code.attribs.push((name, size)),
            "uniform" => code.uniforms.push((name, size)),
            "varying" => code.varyings.push((name, size)),
            "const" => {
                let val = if let Some(e) = init {
                    let mut v = eval(&parse_expr_str(e), &HashMap::new());
                    if size == 16 {
                        v = GVal::M(ident4());
                    } else if size <= 4 {
                        if let GVal::V(a, _) = &v {
                            v = GVal::V(*a, size);
                        }
                    }
                    v
                } else {
                    v1(0.0)
                };
                code.consts.push((name, val));
            }
            _ => {}
        }
    }
}

/// Ищет одиночный '=' (присваивание), пропуская ==, !=, <=, >= и скобки.
fn find_assign(s: &str) -> Option<usize> {
    let b: Vec<char> = s.chars().collect();
    let mut depth = 0i32;
    for i in 0..b.len() {
        let c = b[i];
        if c == '(' || c == '[' || c == '{' {
            depth += 1;
        } else if c == ')' || c == ']' || c == '}' {
            depth -= 1;
        } else if c == '=' && depth == 0 {
            let prev = if i > 0 { b[i - 1] } else { ' ' };
            let next = if i + 1 < b.len() { b[i + 1] } else { ' ' };
            if next == '=' || prev == '=' || prev == '!' || prev == '<' || prev == '>' || prev == '+' || prev == '-' || prev == '*' || prev == '/' {
                continue;
            }
            return Some(s[..i].chars().count());
        }
    }
    None
}

fn parse_body(body: &str, code: &mut GlCode) {
    for raw in split_top(body, ';') {
        let mut s = raw.trim();
        if s.is_empty() {
            continue;
        }
        // управляющие конструкции и блоки пропускаем
        if s.starts_with("if") || s.starts_with("for") || s.starts_with("while") || s.contains('{') || s.contains('}') || s.starts_with("return") || s.starts_with("discard") {
            continue;
        }
        if s.starts_with("++") || s.starts_with("--") {
            continue;
        }
        // объявление с типом: float x = ...; vec3 c = ...;
        let first = s.split_whitespace().next().unwrap_or("");
        if type_size(first).is_some() {
            let after = s[first.len()..].trim();
            let (target_part, init) = match find_assign(after) {
                Some(pos) => {
                    let idx = after.char_indices().nth(pos).map(|(b, _)| b).unwrap_or(after.len());
                    (&after[..idx], Some(after[idx + 1..].trim()))
                }
                None => (after, None),
            };
            let target = limit_name(target_part.trim());
            if target.is_empty() {
                continue;
            }
            let expr = match init {
                Some(e) => parse_expr_str(e),
                None => match type_size(first) {
                    Some(1) | Some(_) => Expr::Num(0.0),
                    None => Expr::Num(0.0),
                },
            };
            code.steps.push(Step { target, swz: None, expr });
            continue;
        }
        // присваивание чему-либо: gl_Position = ...; или v.xy = ...;
        if let Some(pos) = find_assign(s) {
            let idx = s.char_indices().nth(pos).map(|(b, _)| b).unwrap_or(s.len());
            let lhs = s[..idx].trim();
            let rhs = s[idx + 1..].trim();
            let (name, swz) = match lhs.split_once('.') {
                Some((n, sw)) => (limit_name(n.trim()), Some(limit_name(sw.trim()))),
                None => (limit_name(lhs), None),
            };
            if name.is_empty() {
                continue;
            }
            let expr = parse_expr_str(rhs);
            code.steps.push(Step { target: name, swz, expr });
            continue;
        }
        s = s.trim();
        let _ = s;
    }
}

fn parse_gl_code(src: &str, vertex: bool) -> GlCode {
    let clean = strip_comments(src);
    let mut no_pp = String::new();
    for line in clean.lines() {
        if line.trim_start().starts_with('#') {
            continue;
        }
        no_pp.push_str(line);
        no_pp.push('\n');
    }
    let mut code = GlCode::default();
    if let Some(pos) = no_pp.find("void") {
        if let Some(mpos) = no_pp[pos..].find("main") {
            let after = pos + mpos + 4;
            if let Some(ob) = no_pp[after..].find('{') {
                let start = after + ob;
                let chars: Vec<char> = no_pp[start..].chars().collect();
                let mut depth = 0i32;
                let mut end = chars.len();
                for (j, ch) in chars.iter().enumerate() {
                    if *ch == '{' {
                        depth += 1;
                    } else if *ch == '}' {
                        depth -= 1;
                        if depth == 0 {
                            end = j;
                            break;
                        }
                    }
                }
                let body: String = chars[1..end.min(chars.len())].iter().collect();
                let head: String = no_pp[..start].chars().collect();
                parse_decls(&head, &mut code, vertex);
                parse_body(&body, &mut code);
                return code;
            }
        }
    }
    parse_decls(&no_pp, &mut code, vertex);
    code
}

fn eval(e: &Expr, vars: &HashMap<String, GVal>) -> GVal {
    match e {
        Expr::Num(x) => v1(*x),
        Expr::Var(n) => vars.get(n).cloned().unwrap_or_else(|| v1(0.0)),
        Expr::Swz(b, sw) => swizzle_get(&eval(b, vars), sw),
        Expr::Neg(b) => {
            let v = eval(b, vars);
            match v {
                GVal::V(a, n) => GVal::V([-a[0], -a[1], -a[2], -a[3]], n),
                GVal::M(m) => GVal::M(std::array::from_fn(|i| -m[i])),
            }
        }
        Expr::Bin(op, a, b) => bin_op(*op, &eval(a, vars), &eval(b, vars)),
        Expr::Call(name, args) => {
            let vals: Vec<GVal> = args.iter().map(|a| eval(a, vars)).collect();
            if is_ctor(name) {
                construct(name, &vals)
            } else {
                call_func(name, &vals)
            }
        }
    }
}

fn run_code(code: &GlCode, vars: &mut HashMap<String, GVal>, vertex: bool) -> GVal {
    for st in &code.steps {
        let val = eval(&st.expr, vars);
        match &st.swz {
            Some(sw) => {
                let cur = vars.get(&st.target).cloned().unwrap_or_else(|| GVal::V([0.0; 4], 1));
                let upd = swizzle_set(&cur, sw, &val);
                vars.insert(st.target.clone(), upd);
            }
            None => {
                vars.insert(st.target.clone(), val);
            }
        }
    }
    let out = if vertex { "gl_Position" } else { "gl_FragColor" };
    vars.get(out).cloned().unwrap_or_else(|| {
        if vertex {
            GVal::V([0.0, 0.0, 0.0, 1.0], 4)
        } else {
            GVal::V([1.0, 1.0, 1.0, 1.0], 4)
        }
    })
}

// ---------------------------------------------------------------- WebGL --

#[derive(Clone, Copy, Default)]
struct Attr {
    buf: Option<usize>,
    size: i32,
    stride: i32,
    offset: i32,
}

struct Shader {
    kind: u32,
    src: String,
    ok: bool,
}

struct Program {
    vert: Option<usize>,
    frag: Option<usize>,
    linked: bool,
    vcode: GlCode,
    fcode: GlCode,
    locs: Vec<(String, usize)>,
    uniforms: HashMap<String, GVal>,
}

#[derive(Clone)]
struct Vertex {
    clip: [f32; 4],
    vary: Vec<[f32; 4]>,
}

struct Proj {
    x: f32,
    y: f32,
    z: f32,
    invw: f32,
    vary: Vec<[f32; 4]>,
}

pub struct WebGl {
    pub w: i32,
    pub h: i32,
    pub color: Vec<u32>,
    pub depth: Vec<f32>,
    clear_color: [f32; 4],
    clear_depth: f32,
    vp: Option<(i32, i32, i32, i32)>,
    depth_test: bool,
    cull: bool,
    shaders: Vec<Shader>,
    programs: Vec<Program>,
    bufs: Vec<Vec<f32>>,
    bound_array: Option<usize>,
    bound_elem: Option<usize>,
    cur: Option<usize>,
    attribs: [Attr; 8],
    enabled: [bool; 8],
}

impl WebGl {
    pub fn new(w: i32, h: i32) -> WebGl {
        let w = w.clamp(1, 2048);
        let h = h.clamp(1, 2048);
        WebGl {
            w,
            h,
            color: vec![0x000000; (w * h) as usize],
            depth: vec![1.0; (w * h) as usize],
            clear_color: [0.0, 0.0, 0.0, 1.0],
            clear_depth: 1.0,
            vp: None,
            depth_test: false,
            cull: false,
            shaders: Vec::new(),
            programs: Vec::new(),
            bufs: Vec::new(),
            bound_array: None,
            bound_elem: None,
            cur: None,
            attribs: [Attr::default(); 8],
            enabled: [false; 8],
        }
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        let w = w.clamp(1, 2048);
        let h = h.clamp(1, 2048);
        self.w = w;
        self.h = h;
        self.color = vec![0x000000; (w * h) as usize];
        self.depth = vec![1.0; (w * h) as usize];
        self.vp = None;
    }

    // --- шейдеры и программы ---

    pub fn create_shader(&mut self, kind: u32) -> u32 {
        self.shaders.push(Shader { kind, src: String::new(), ok: false });
        (self.shaders.len() - 1) as u32
    }

    pub fn shader_source(&mut self, sh: u32, src: &str) {
        if let Some(s) = self.shaders.get_mut(sh as usize) {
            s.src = src.to_string();
        }
    }

    pub fn compile_shader(&mut self, sh: u32) -> bool {
        match self.shaders.get_mut(sh as usize) {
            Some(s) => {
                s.ok = !s.src.trim().is_empty();
                s.ok
            }
            None => false,
        }
    }

    pub fn create_program(&mut self) -> u32 {
        self.programs.push(Program {
            vert: None,
            frag: None,
            linked: false,
            vcode: GlCode::default(),
            fcode: GlCode::default(),
            locs: Vec::new(),
            uniforms: HashMap::new(),
        });
        (self.programs.len() - 1) as u32
    }

    pub fn attach_shader(&mut self, prog: u32, sh: u32) {
        let Some(p) = self.programs.get_mut(prog as usize) else { return };
        match self.shaders.get(sh as usize).map(|s| s.kind) {
            Some(k) if k == VERTEX_SHADER => p.vert = Some(sh as usize),
            Some(_) => p.frag = Some(sh as usize),
            None => {}
        }
    }

    pub fn link_program(&mut self, prog: u32) -> bool {
        let Some(p) = self.programs.get_mut(prog as usize) else { return false };
        let vcode = p.vert.and_then(|i| self.shaders.get(i)).map(|s| parse_gl_code(&s.src, true)).unwrap_or_default();
        let fcode = p.frag.and_then(|i| self.shaders.get(i)).map(|s| parse_gl_code(&s.src, false)).unwrap_or_default();
        p.locs = vcode
            .attribs
            .iter()
            .enumerate()
            .map(|(i, (n, _))| (n.clone(), i))
            .collect();
        p.vcode = vcode;
        p.fcode = fcode;
        p.linked = true;
        true
    }

    pub fn use_program(&mut self, prog: u32) {
        self.cur = Some(prog as usize);
    }

    pub fn get_attrib_location(&mut self, prog: u32, name: &str) -> i32 {
        let Some(p) = self.programs.get_mut(prog as usize) else { return -1 };
        if let Some((_, loc)) = p.locs.iter().find(|(n, _)| n == name) {
            return *loc as i32;
        }
        let loc = p.locs.len();
        if loc >= 8 {
            return -1;
        }
        p.locs.push((name.to_string(), loc));
        loc as i32
    }

    pub fn set_uniform(&mut self, loc: &str, vals: &[f32]) {
        let Some(pi) = self.cur else { return };
        let Some(p) = self.programs.get_mut(pi) else { return };
        if vals.len() >= 16 {
            let mut m = [0f32; 16];
            for (i, v) in vals.iter().take(16).enumerate() {
                m[i] = *v;
            }
            p.uniforms.insert(loc.to_string(), GVal::M(m));
        } else {
            let n = vals.len().clamp(1, 4) as u8;
            let mut v = [0f32; 4];
            for (i, x) in vals.iter().take(4).enumerate() {
                v[i] = *x;
            }
            p.uniforms.insert(loc.to_string(), GVal::V(v, n));
        }
    }

    // --- буферы и атрибуты ---

    pub fn create_buffer(&mut self) -> u32 {
        self.bufs.push(Vec::new());
        (self.bufs.len() - 1) as u32
    }

    pub fn bind_buffer(&mut self, target: u32, buf: Option<u32>) {
        if target == ELEMENT_ARRAY_BUFFER {
            self.bound_elem = buf.map(|b| b as usize);
        } else {
            self.bound_array = buf.map(|b| b as usize);
        }
    }

    pub fn buffer_data_f32(&mut self, target: u32, data: &[f32]) {
        let buf = if target == ELEMENT_ARRAY_BUFFER { self.bound_elem } else { self.bound_array };
        if let Some(b) = buf {
            if let Some(slot) = self.bufs.get_mut(b) {
                slot.clear();
                slot.extend_from_slice(data);
            }
        }
    }

    pub fn buffer_data_u16(&mut self, target: u32, data: &[u16]) {
        let target = if target == ELEMENT_ARRAY_BUFFER { target } else { ELEMENT_ARRAY_BUFFER };
        let buf = if target == ELEMENT_ARRAY_BUFFER { self.bound_elem } else { self.bound_array };
        if let Some(b) = buf {
            if let Some(slot) = self.bufs.get_mut(b) {
                slot.clear();
                slot.extend(data.iter().map(|v| *v as f32));
            }
        }
    }

    pub fn vertex_attrib_pointer(&mut self, loc: i32, size: i32, stride: i32, offset: i32) {
        if loc >= 0 && loc < 8 {
            let l = loc as usize;
            self.attribs[l].buf = self.bound_array;
            self.attribs[l].size = size.clamp(1, 4);
            self.attribs[l].stride = stride;
            self.attribs[l].offset = offset;
        }
    }

    pub fn set_attrib_enabled(&mut self, loc: i32, on: bool) {
        if loc >= 0 && loc < 8 {
            self.enabled[loc as usize] = on;
        }
    }

    // --- состояние ---

    pub fn clear_color(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.clear_color = [r, g, b, a];
    }

    pub fn clear(&mut self, mask: u32) {
        if mask & 0x4000 != 0 {
            let r = (self.clear_color[0].clamp(0.0, 1.0) * 255.0).round() as u32;
            let g = (self.clear_color[1].clamp(0.0, 1.0) * 255.0).round() as u32;
            let b = (self.clear_color[2].clamp(0.0, 1.0) * 255.0).round() as u32;
            self.color.fill((r << 16) | (g << 8) | b);
        }
        if mask & 0x0100 != 0 {
            self.depth.fill(self.clear_depth);
        }
    }

    pub fn viewport(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.vp = Some((x, y, w.max(1), h.max(1)));
    }

    pub fn set_depth_test(&mut self, on: bool) {
        self.depth_test = on;
    }

    pub fn set_clear_depth(&mut self, d: f32) {
        self.clear_depth = d.clamp(0.0, 1.0);
    }

    pub fn set_cull(&mut self, on: bool) {
        self.cull = on;
    }

    // --- отрисовка ---

    pub fn draw_arrays(&mut self, mode: u32, first: i32, count: i32) {
        if count <= 0 {
            return;
        }
        let first = first.max(0) as usize;
        let idx: Vec<usize> = (first..first + count as usize).collect();
        self.draw_indexed(mode, &idx);
    }

    pub fn draw_elements(&mut self, mode: u32, count: i32, offset: i32) {
        if count <= 0 {
            return;
        }
        let Some(b) = self.bound_elem else { return };
        let data = match self.bufs.get(b) {
            Some(d) => d.clone(),
            None => return,
        };
        let start = (offset / 2).max(0) as usize;
        let mut idx = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            if let Some(v) = data.get(start + i) {
                idx.push(*v as usize);
            }
        }
        self.draw_indexed(mode, &idx);
    }

    fn draw_indexed(&mut self, mode: u32, indices: &[usize]) {
        let pi = match self.cur {
            Some(p) if p < self.programs.len() => p,
            _ => return,
        };
        if !self.programs[pi].linked || indices.is_empty() {
            return;
        }
        let vcode = self.programs[pi].vcode.clone();
        let fcode = self.programs[pi].fcode.clone();
        let uniforms = self.programs[pi].uniforms.clone();
        let locs = self.programs[pi].locs.clone();
        let attrs = self.attribs;
        let vary_decls: Vec<(String, u8)> = if vcode.varyings.is_empty() {
            fcode.varyings.clone()
        } else {
            vcode.varyings.clone()
        };
        // вершинный шейдер для каждой вершины
        let mut verts: Vec<Vertex> = Vec::with_capacity(indices.len());
        for &vi in indices {
            let mut vars = uniforms.clone();
            for (name, loc) in &locs {
                if *loc >= 8 {
                    continue;
                }
                let a = attrs[*loc];
                let size = vcode
                    .attribs
                    .iter()
                    .find(|(n, _)| n == name)
                    .map(|(_, s)| (*s).clamp(1, 4) as usize)
                    .unwrap_or(3);
                let mut comps = [0f32, 0.0, 0.0, 1.0];
                if let Some(b) = a.buf {
                    if let Some(data) = self.bufs.get(b) {
                        let st = if a.stride > 0 { a.stride / 4 } else { a.size.max(1) as i32 };
                        let off = a.offset / 4;
                        let base = off + st * vi as i32;
                        let cnt = a.size.clamp(1, 4) as usize;
                        for k in 0..cnt.min(4) {
                            let id = base + k as i32;
                            if id >= 0 && (id as usize) < data.len() {
                                comps[k] = data[id as usize];
                            }
                        }
                    }
                }
                let gv = match size {
                    1 => GVal::V([comps[0], 0.0, 0.0, 0.0], 1),
                    2 => GVal::V([comps[0], comps[1], 0.0, 0.0], 2),
                    3 => GVal::V([comps[0], comps[1], comps[2], 0.0], 3),
                    _ => GVal::V(comps, 4),
                };
                vars.insert(name.clone(), gv);
            }
            let pos = run_code(&vcode, &mut vars, true);
            let clip = pos.v4();
            let mut vary = Vec::with_capacity(vary_decls.len());
            for (vn, _) in &vary_decls {
                vary.push(vars.get(vn).cloned().unwrap_or(GVal::V([0.0; 4], 4)).v4());
            }
            verts.push(Vertex { clip, vary });
        }
        let const_col = const_frag_color(&fcode, &uniforms, &vary_decls);
        match mode {
            4 => {
                // TRIANGLES
                let mut i = 0;
                while i + 2 < verts.len() {
                    self.raster_triangle(&verts[i], &verts[i + 1], &verts[i + 2], &fcode, &uniforms, &vary_decls, &const_col);
                    i += 3;
                }
            }
            5 => {
                // TRIANGLE_STRIP
                for i in 0..verts.len().saturating_sub(2) {
                    if i % 2 == 0 {
                        self.raster_triangle(&verts[i], &verts[i + 1], &verts[i + 2], &fcode, &uniforms, &vary_decls, &const_col);
                    } else {
                        self.raster_triangle(&verts[i + 1], &verts[i], &verts[i + 2], &fcode, &uniforms, &vary_decls, &const_col);
                    }
                }
            }
            6 => {
                // TRIANGLE_FAN
                for i in 1..verts.len().saturating_sub(1) {
                    self.raster_triangle(&verts[0], &verts[i], &verts[i + 1], &fcode, &uniforms, &vary_decls, &const_col);
                }
            }
            0 => {
                // POINTS
                for v in &verts {
                    self.draw_point(v, &fcode, &uniforms, &vary_decls, &const_col);
                }
            }
            1 | 2 | 3 => {
                // LINES / LINE_LOOP / LINE_STRIP
                let n = verts.len();
                if mode == 1 {
                    let mut i = 0;
                    while i + 1 < n {
                        self.draw_line(&verts[i], &verts[i + 1], &fcode, &uniforms, &vary_decls, &const_col);
                        i += 2;
                    }
                } else {
                    for i in 0..n.saturating_sub(1) {
                        self.draw_line(&verts[i], &verts[i + 1], &fcode, &uniforms, &vary_decls, &const_col);
                    }
                    if mode == 2 && n > 2 {
                        self.draw_line(&verts[n - 1], &verts[0], &fcode, &uniforms, &vary_decls, &const_col);
                    }
                }
            }
            _ => {}
        }
    }

    fn project(&self, v: &Vertex) -> Option<Proj> {
        let w = v.clip[3];
        if w <= 1e-7 {
            return None;
        }
        let inv = 1.0 / w;
        let nx = v.clip[0] * inv;
        let ny = v.clip[1] * inv;
        let nz = v.clip[2] * inv;
        let (vx, vy, vw, vh) = self.vp.unwrap_or((0, 0, self.w, self.h));
        let x = vx as f32 + (nx * 0.5 + 0.5) * vw as f32;
        let y = vy as f32 + (0.5 - ny * 0.5) * vh as f32;
        let vary = v.vary.iter().map(|a| [a[0] * inv, a[1] * inv, a[2] * inv, a[3] * inv]).collect();
        Some(Proj { x, y, z: nz, invw: inv, vary })
    }

    fn put_pixel(&mut self, x: i32, y: i32, z: f32, col: [f32; 4]) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            return;
        }
        let d = z * 0.5 + 0.5;
        if self.depth_test {
            if d < 0.0 || d > 1.0 {
                return;
            }
            let idx = (y * self.w + x) as usize;
            if d >= self.depth[idx] {
                return;
            }
            self.depth[idx] = d;
        }
        if col[3] <= 0.0 {
            return;
        }
        let r = (col[0].clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (col[1].clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (col[2].clamp(0.0, 1.0) * 255.0).round() as u32;
        let idx = (y * self.w + x) as usize;
        self.color[idx] = (r << 16) | (g << 8) | b;
    }

    fn draw_point(&mut self, v: &Vertex, fcode: &GlCode, uniforms: &HashMap<String, GVal>, vary_decls: &[(String, u8)], const_col: &Option<[f32; 4]>) {
        if let Some(p) = self.project(v) {
            let col = match const_col {
                Some(c) => *c,
                None => eval_frag(fcode, uniforms, vary_decls, &p.vary),
            };
            self.put_pixel(p.x as i32, p.y as i32, p.z, col);
        }
    }

    fn draw_line(&mut self, a: &Vertex, b: &Vertex, fcode: &GlCode, uniforms: &HashMap<String, GVal>, vary_decls: &[(String, u8)], const_col: &Option<[f32; 4]>) {
        let (pa, pb) = match (self.project(a), self.project(b)) {
            (Some(x), Some(y)) => (x, y),
            _ => return,
        };
        let dx = pb.x - pa.x;
        let dy = pb.y - pa.y;
        let steps = dx.abs().max(dy.abs()).ceil().clamp(1.0, 4096.0) as i32;
        let nv = vary_decls.len().min(8);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = pa.x + dx * t;
            let y = pa.y + dy * t;
            let z = pa.z + (pb.z - pa.z) * t;
            let col = match const_col {
                Some(c) => *c,
                None => {
                    let mut vary = [[0f32; 4]; 8];
                    for j in 0..nv {
                        for k in 0..4 {
                            vary[j][k] = pa.vary[j][k] + (pb.vary[j][k] - pa.vary[j][k]) * t;
                        }
                    }
                    eval_frag(fcode, uniforms, vary_decls, &vary[..nv])
                }
            };
            self.put_pixel(x.round() as i32, y.round() as i32, z, col);
        }
    }

    fn raster_triangle(&mut self, va: &Vertex, vb: &Vertex, vc: &Vertex, fcode: &GlCode, uniforms: &HashMap<String, GVal>, vary_decls: &[(String, u8)], const_col: &Option<[f32; 4]>) {
        // отсечение по 6 плоскостям пирамиды видимости в однородных координатах
        let mut poly: Vec<Vertex> = vec![va.clone(), vb.clone(), vc.clone()];
        for plane in 0..6 {
            poly = clip_poly(&poly, plane);
            if poly.len() < 3 {
                return;
            }
        }
        let nv = vary_decls.len().min(8);
        for k in 1..poly.len() - 1 {
            let (a, b, c) = match (self.project(&poly[0]), self.project(&poly[k]), self.project(&poly[k + 1])) {
                (Some(a), Some(b), Some(c)) => (a, b, c),
                _ => continue,
            };
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-4 {
                continue;
            }
            if self.cull && area > 0.0 {
                continue;
            }
            let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
            let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
            let maxx = a.x.max(b.x).max(c.x).ceil().min((self.w - 1) as f32) as i32;
            let maxy = a.y.max(b.y).max(c.y).ceil().min((self.h - 1) as f32) as i32;
            if minx > maxx || miny > maxy {
                continue;
            }
            let inv_area = 1.0 / area;
            for py in miny..=maxy {
                let fy = py as f32 + 0.5;
                for px in minx..=maxx {
                    let fx = px as f32 + 0.5;
                    let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) * inv_area;
                    let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) * inv_area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }
                    let z = w0 * a.z + w1 * b.z + w2 * c.z;
                    let col = match const_col {
                        Some(c) => *c,
                        None => {
                            let mut vary = [[0f32; 4]; 8];
                            let invw = w0 * a.invw + w1 * b.invw + w2 * c.invw;
                            if invw.abs() > 1e-9 {
                                for j in 0..nv {
                                    for t in 0..4 {
                                        vary[j][t] = (w0 * a.vary[j][t] + w1 * b.vary[j][t] + w2 * c.vary[j][t]) / invw;
                                    }
                                }
                            }
                            eval_frag(fcode, uniforms, vary_decls, &vary[..nv])
                        }
                    };
                    self.put_pixel(px, py, z, col);
                }
            }
        }
    }
}

fn clip_poly(poly: &[Vertex], plane: usize) -> Vec<Vertex> {
    let dist = |c: &[f32; 4]| -> f32 {
        match plane {
            0 => c[0] + c[3],
            1 => c[3] - c[0],
            2 => c[1] + c[3],
            3 => c[3] - c[1],
            4 => c[2] + c[3],
            _ => c[3] - c[2],
        }
    };
    let mut out = Vec::new();
    let n = poly.len();
    for i in 0..n {
        let a = &poly[i];
        let b = &poly[(i + 1) % n];
        let da = dist(&a.clip);
        let db = dist(&b.clip);
        let ina = da >= 0.0;
        let inb = db >= 0.0;
        if ina {
            out.push(a.clone());
        }
        if ina != inb {
            let t = (da / (da - db)).clamp(0.0, 1.0);
            let mut clip = [0f32; 4];
            for k in 0..4 {
                clip[k] = a.clip[k] + (b.clip[k] - a.clip[k]) * t;
            }
            let vary: Vec<[f32; 4]> = a
                .vary
                .iter()
                .zip(b.vary.iter())
                .map(|(x, y)| [x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t, x[3] + (y[3] - x[3]) * t])
                .collect();
            out.push(Vertex { clip, vary });
        }
    }
    out
}

fn expr_uses(e: &Expr, banned: &dyn Fn(&str) -> bool) -> bool {
    match e {
        Expr::Num(_) => false,
        Expr::Var(n) => banned(n),
        Expr::Swz(b, _) => expr_uses(b, banned),
        Expr::Neg(b) => expr_uses(b, banned),
        Expr::Bin(_, a, b) => expr_uses(a, banned) || expr_uses(b, banned),
        Expr::Call(_, args) => args.iter().any(|a| expr_uses(a, banned)),
    }
}

fn eval_frag(fcode: &GlCode, uniforms: &HashMap<String, GVal>, vary_decls: &[(String, u8)], vary: &[[f32; 4]]) -> [f32; 4] {
    let mut vars = uniforms.clone();
    for (i, (n, sz)) in vary_decls.iter().enumerate() {
        if i < vary.len() {
            vars.insert(n.clone(), GVal::V(vary[i], (*sz).clamp(1, 4)));
        }
    }
    let c = run_code(fcode, &mut vars, false);
    c.v4()
}

fn const_frag_color(fcode: &GlCode, uniforms: &HashMap<String, GVal>, vary_decls: &[(String, u8)]) -> Option<[f32; 4]> {
    if fcode.steps.is_empty() {
        return Some([1.0, 1.0, 1.0, 1.0]);
    }
    let banned = |n: &str| -> bool {
        n == "gl_FragCoord" || uniforms.contains_key(n) || vary_decls.iter().any(|(vn, _)| vn == n)
    };
    for st in &fcode.steps {
        if expr_uses(&st.expr, &banned) {
            return None;
        }
    }
    let mut vars = HashMap::new();
    for (n, v) in &fcode.consts {
        vars.insert(n.clone(), v.clone());
    }
    let c = run_code(fcode, &mut vars, false);
    Some(c.v4())
}
