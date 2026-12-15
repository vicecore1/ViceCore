//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//!
//! Which passes run is `emit::shader_opt()` (`LARP_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

use std::collections::HashMap;

use super::{
    Attr, Bin, Cast, Const, Func, MdDef, Module, Op, Term, Ty, TypeDef, V, for_each_operand, pred,
    successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// Not a pass over the module: enables Safe AMD Fast-FP (`0x19` without
/// `nnan`/`ninf` on RX 6000/7000, full `0x1f` on RDNA 4 and non-AMD) on
/// non-strict f32 ops plus fast `med3 -> saturate` and `trig_turns` lowering.
pub const FAST_FP: u32 = 128;
/// The passes over the module.
pub const MODULE: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED;
/// Every pass.
pub const ALL: u32 = MODULE | FIRST | FAST_FP;

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// An actual 16-bit float, after dead instructions have been removed.
    pub native_half: bool,
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
}

/// What makes two instructions without an effect the same value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Bin(u8, u8, V, V),
    Cast(u8, Ty, V),
    Cmp(u8, V, V),
    Select(V, V, V),
    Extract(V, u32),
    Call(u32, Vec<V>),
    Gep(Ty, V, Vec<V>),
    Load(V),
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
struct Tree {
    order: Vec<usize>,
    idom: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    preds: Vec<Vec<usize>>,
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there,
/// and comparisons (by their operands) with a known outcome.
#[derive(Default)]
struct Facts {
    bits: HashMap<V, bool>,
    compares: HashMap<(u8, V, V), bool>,
}

/// The facts a block added, to forget when its part of the tree is done.
#[derive(Default)]
struct Learned {
    bits: Vec<V>,
    compares: Vec<(u8, V, V)>,
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer, resize a resource or
        // change its lane's number (larp PR #1635).
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy")
                || name.starts_with("getDimensions")
                || name == "waveGetLaneIndex" =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

impl Module {
    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    pub(crate) fn optimise(&mut self, passes: u32) {
        let effects = (passes & (FOLD | REUSE | FACTS | LOADS | FIXED | DEAD) != 0)
            .then(|| self.effects());
        let mut dead_clean = false;
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
            let effects = effects.as_deref().expect("effects computed");
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            for _ in 0..4 {
                let mut changed = self.merge(passes, effects);
                let mut reached = None;
                if passes & FOLD != 0 {
                    changed |= self.retype_float_phis();
                    let pruned = self.prune();
                    changed |= pruned;
                    changed |= self.branch_on_plain_conditions();
                    changed |= self.fold_uniform_wave_reads();
                    if changed {
                        dead_clean = false;
                    }
                    if passes & DEAD != 0 && !dead_clean {
                        // Drop dead ALU and unread phis first so dead diamonds
                        // become empty trampolines for `simplify_cfg`.
                        reached = Some(self.drop_dead_insts(effects));
                        dead_clean = true;
                    }
                    let simplified = self.simplify_cfg(reached);
                    if simplified {
                        dead_clean = false;
                    }
                    changed |= simplified;
                } else if changed {
                    dead_clean = false;
                }
                if passes & FIXED != 0 && self.hoist_loops(passes) {
                    dead_clean = false;
                    changed = true;
                }
                if !changed {
                    break;
                }
            }
        }
        if passes & DEAD != 0 {
            if !dead_clean {
                let effects = effects.as_deref().expect("effects computed");
                self.drop_dead_insts(effects);
            }
            self.drop_unused_functions();
            self.drop_unused_tables();
        }
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            order,
            idom,
            children,
            preds,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, learned: &mut Learned, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits.contains_key(&v) {
            return;
        }
        facts.bits.insert(v, holds);
        learned.bits.push(v);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, learned, depth - 1);
                self.learn(b, true, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, learned, depth - 1);
                self.learn(b, false, facts, learned, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, learned, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    learned.compares.push(key);
                }
            }
            _ => {}
        }
    }

    fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// Whether constant `v` (`from -> to`) can be bitcast without emitting an instruction.
    fn can_const_bitcast(&self, v: V, from: Ty, to: Ty) -> bool {
        let V::Const(c) = v else { return false };
        let Some(to_ty) = self.types.get(to.0 as usize) else {
            return false;
        };
        let to_float = matches!(to_ty, TypeDef::Float);
        match self.consts.get(c as usize).map(|(_, k)| k) {
            Some(Const::Int(bits)) if to_float && self.int_bits(from) == Some(32) => {
                let b32 = *bits as u32;
                !((b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0)
            }
            Some(Const::Float(_)) if self.int_bits(to) == Some(32) => true,
            Some(Const::Undef) => true,
            _ => false,
        }
    }

    /// Whether `v` (`from -> to`) can be reinterpreted without emitting a bitcast instruction.
    fn can_free_bitcast(&self, v: V, from: Ty, to: Ty) -> bool {
        if let V::Inst(j) = v
            && let Op::Cast(Cast::Bitcast, z) = self.insts[j as usize].op
            && self.type_of(z) == to
        {
            return true;
        }
        self.can_const_bitcast(v, from, to)
    }

    /// Constant bitcast `from -> to` without emitting an instruction,
    /// rejecting signaling-NaN integer bit patterns into `f32`.
    fn const_bitcast(&mut self, v: V, from: Ty, to: Ty) -> Option<V> {
        let V::Const(c) = v else { return None };
        let to_float = matches!(self.types.get(to.0 as usize)?, TypeDef::Float);
        match self.consts.get(c as usize)?.1 {
            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                let b32 = bits as u32;
                if (b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0 {
                    return None;
                }
                Some(self.f32(b32))
            }
            Const::Float(bits) if self.int_bits(to) == Some(32) => {
                Some(self.int_const(to, i64::from(bits as i32)))
            }
            Const::Undef => Some(self.undef(to)),
            _ => None,
        }
    }

    /// Reinterprets `v` (`from -> to`) for free when `v` is an inverse bitcast
    /// from `to` or a bitcastable constant.
    fn free_bitcast(&mut self, v: V, from: Ty, to: Ty) -> Option<V> {
        if let V::Inst(j) = v
            && let Op::Cast(Cast::Bitcast, z) = self.insts[j as usize].op
            && self.type_of(z) == to
        {
            return Some(z);
        }
        self.const_bitcast(v, from, to)
    }

    /// An integer constant's width and value (the bits of that width).
    fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => Some(a),
                    (Bin::Mul, Some(1), _) => Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => Some(a),
                    (Bin::And, _, Some(m)) if m == all => Some(a),
                    (Bin::And, Some(m), _) if m == all => Some(b),
                    (Bin::Or, _, Some(m)) if m == all => Some(b),
                    (Bin::Or, Some(m), _) if m == all => Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => Some(a),
                    _ => {
                        if op == Bin::LShr
                            && let Some(sh) = kb
                            && sh > 0
                            && sh < u64::from(bits)
                        {
                            // `(x << k) >> k == x & ((1 << (bits - k)) - 1)` for `0 < k < bits`.
                            if let V::Inst(ai) = a
                                && let Op::Bin(Bin::Shl, x, sh2) = self.insts[ai as usize].op
                                && self.int_k(sh2).map(|k| k.1) == Some(sh)
                            {
                                let keep = mask(bits - sh as u32);
                                let mask_v = self.k(ty, bits, keep);
                                self.insts[i as usize].op = Op::Bin(Bin::And, x, mask_v);
                                *changed = true;
                                return None;
                            }
                            // Extracting the upper half of a packed pair `lo | (hi << k)` where
                            // `lo` fits strictly in the lower `k` bits gives `hi` directly when
                            // `hi` fits in `bits - k` bits (larp PR #3656).
                            let sh32 = sh as u32;
                            let fits_below = |v: V, width: u32| -> bool {
                                let limit = mask(width);
                                if let Some((_, k)) = self.int_k(v) {
                                    return k <= limit;
                                }
                                let V::Inst(idx) = v else { return false };
                                match self.insts[idx as usize].op {
                                    Op::Cast(Cast::ZExt, inner) => {
                                        self.int_bits(self.type_of(inner)).is_some_and(|w| w <= width)
                                    }
                                    Op::Bin(Bin::And, lhs, rhs) => {
                                        self.int_k(lhs).is_some_and(|(_, k)| k <= limit)
                                            || self.int_k(rhs).is_some_and(|(_, k)| k <= limit)
                                    }
                                    _ => false,
                                }
                            };
                            if let V::Inst(oi) = a
                                && let Op::Bin(Bin::Or, x, y) = self.insts[oi as usize].op
                            {
                                let check_pair = |lo: V, hi: V| -> Option<V> {
                                    if !fits_below(lo, sh32) {
                                        return None;
                                    }
                                    let V::Inst(si) = hi else { return None };
                                    let Op::Bin(Bin::Shl, val, s) = self.insts[si as usize].op else {
                                        return None;
                                    };
                                    (self.int_k(s).is_some_and(|(_, k)| k == sh)
                                        && fits_below(val, bits - sh32))
                                    .then_some(val)
                                };
                                if let Some(v) = check_pair(x, y).or_else(|| check_pair(y, x)) {
                                    return Some(v);
                                }
                            }
                        }
                        None
                    }
                }
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                let mut inner = false;
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1)
                    && self.int_k(t).is_some_and(|k| k.1 == 1)
                    && self.int_k(f).is_some_and(|k| k.1 == 0)
                {
                    return Some(c);
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let is_i32_f32_pair = (self.int_bits(from) == Some(32)
                            && self.types[ty.0 as usize] == TypeDef::Float)
                            || (self.types[from.0 as usize] == TypeDef::Float
                                && self.int_bits(ty) == Some(32));
                        if is_i32_f32_pair
                            && let V::Inst(s) = x
                            && let Op::Select(c, a, b) = self.insts[s as usize].op
                            && self.can_free_bitcast(a, from, ty)
                            && self.can_free_bitcast(b, from, ty)
                        {
                            let a2 = self.free_bitcast(a, from, ty).expect("pre-checked a");
                            let b2 = self.free_bitcast(b, from, ty).expect("pre-checked b");
                            self.insts[i as usize].op = Op::Select(c, a2, b2);
                            *changed = true;
                            return None;
                        }
                        self.const_bitcast(x, from, ty)
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        // Truncating a packed pair `lo | (hi << k)` (`k >= to`) or a value masked
                        // with all low `to` bits set preserves only `lo` (larp PR #3656).
                        if op == Cast::Trunc
                            && let V::Inst(y) = x
                        {
                            let to_mask = mask(to);
                            let inner = match self.insts[y as usize].op {
                                Op::Bin(Bin::And, v, m)
                                    if self.int_k(m).is_some_and(|(_, k)| k & to_mask == to_mask) =>
                                {
                                    Some(v)
                                }
                                Op::Bin(Bin::And, m, v)
                                    if self.int_k(m).is_some_and(|(_, k)| k & to_mask == to_mask) =>
                                {
                                    Some(v)
                                }
                                Op::Bin(Bin::Or, a, b) => {
                                    let high_only = |v: V| -> bool {
                                        let V::Inst(si) = v else { return false };
                                        let Op::Bin(Bin::Shl, _, s) = self.insts[si as usize].op else {
                                            return false;
                                        };
                                        self.int_k(s).is_some_and(|(_, k)| k >= u64::from(to))
                                    };
                                    if high_only(b) {
                                        Some(a)
                                    } else if high_only(a) {
                                        Some(b)
                                    } else {
                                        None
                                    }
                                }
                                _ => None,
                            };
                            if let Some(inner) = inner {
                                if let V::Inst(z) = inner
                                    && let Op::Cast(Cast::ZExt | Cast::SExt, src) = self.insts[z as usize].op
                                    && self.type_of(src) == ty
                                {
                                    return Some(src);
                                }
                                self.insts[i as usize].op = Op::Cast(Cast::Trunc, inner);
                                *changed = true;
                                return None;
                            }
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What kind of instruction `i` is for merging.
    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                match base {
                    V::Global(g) if self.globals[g as usize].init.is_some() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            let Op::Call(f, _) = &self.insts[i as usize].op else {
                return false;
            };
            let name = self.funcs[*f as usize].name.as_str();
            let name = name.strip_prefix("dx.op.").unwrap_or(name);
            name.starts_with("bufferStore") || name.starts_with("rawBufferStore") || name.starts_with("atomic")
        })
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool) -> bool {
        let call = |v: V, name: &str| -> Option<&[V]> {
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (self.funcs[*f as usize].name == name).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        let name = name.strip_prefix("dx.op.").unwrap_or(name);
        if !(name.starts_with("rawBufferLoad") || name.starts_with("bufferLoad")) {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, "dx.op.annotateHandle")?;
            let made = call(*annotated.get(1)?, "dx.op.createHandleFromBinding")?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    fn key(&self, i: u32) -> Option<Key> {
        let inst = &self.insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                // Integer sums, products and bit operations whichever way
                // round; float ones as written (which NaN an operation of
                // two NaNs gives is the hardware's choice by operand).
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && self.int_bits(inst.ty).is_some();
                let (a, b) = if commutes && b < a {
                    (*b, *a)
                } else {
                    (*a, *b)
                };
                Key::Bin(*op as u8, inst.flags, a, b)
            }
            Op::Cast(op, v) => Key::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => Key::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => Key::Select(*c, *t, *f),
            Op::Extract(a, n) => Key::Extract(*a, *n),
            Op::Call(f, args) => Key::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => Key::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => Key::Load(*p),
            _ => return None,
        })
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    fn merge(&mut self, passes: u32, effects: &[Effect]) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let fixed = (passes & FIXED != 0).then(|| !self.stores_to_buffers());
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known: HashMap<Key, V> = HashMap::new();
        // The reads of the block being walked since its last store.
        let mut read: HashMap<Key, V> = HashMap::new();
        let mut facts = Facts::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(Vec<Key>, Learned),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(keys, learned) => {
                    for k in keys {
                        known.remove(&k);
                    }
                    for v in learned.bits {
                        facts.bits.remove(&v);
                    }
                    for k in learned.compares {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            let mut added = Vec::new();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            let mut learned = Learned::default();
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, &mut learned, 8);
            }
            let known_bit = |facts: &Facts, v: V| match facts.bits.get(&v) {
                Some(true) => yes,
                Some(false) => no,
                None => v,
            };
            read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                let mut joins: HashMap<Vec<(usize, V)>, V> = HashMap::new();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = incoming
                        .iter()
                        .map(|&(v, from)| (from, resolve(&repl, v)))
                        .collect();
                    key.sort();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) => {
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    let bit = known_bit(&facts, v);
                    changed |= bit != v;
                    bit
                });
                if let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed.is_some_and(|every| self.fixed_read(i, every)),
                    _ => false,
                };
                if unchanging && let Some(key) = self.key(i) {
                    if let Some(&first) = known.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    known.insert(key.clone(), V::Inst(i));
                    added.push(key);
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Some(key) = self.key(i)
                {
                    if let Some(&first) = read.get(&key) {
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    read.insert(key, V::Inst(i));
                }
                if class == Effect::Writes {
                    read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = known_bit(&facts, resolve(&repl, c));
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(added, learned));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// Safe loop-invariant code motion (`FIXED`): hoists loop-invariant pure
    /// arithmetic, handle creation, constant-buffer loads, and immutable host
    /// table (`t252`/`t253`/`t255`) reads out of natural loops into a unique
    /// preheader block, letting downstream `merge()` deduplicate them across
    /// the whole function.
    fn hoist_loops(&mut self, passes: u32) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let tree = self.dominator_tree();
        let n = self.blocks.len();
        let dominates = |idom: &[usize], a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            while b != 0 {
                let next = idom[b];
                if next == usize::MAX || next == b {
                    return false;
                }
                b = next;
                if b == a {
                    return true;
                }
            }
            a == 0
        };
        // Collect natural loops grouped by header.
        let mut by_header: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for &latch in &tree.order {
            for &succ in successors(self.blocks[latch].term).iter() {
                if dominates(&tree.idom, succ, latch) {
                    by_header.entry(succ).or_default().push(latch);
                }
            }
        }
        if by_header.is_empty() {
            return false;
        }
        let mut loops: Vec<(usize, Vec<usize>, Vec<bool>)> = Vec::with_capacity(by_header.len());
        for (header, latches) in by_header {
            let mut in_loop = vec![false; n];
            in_loop[header] = true;
            let mut work = Vec::new();
            for latch in latches {
                if !in_loop[latch] {
                    in_loop[latch] = true;
                    work.push(latch);
                }
            }
            while let Some(b) = work.pop() {
                for &p in &tree.preds[b] {
                    if !in_loop[p] {
                        in_loop[p] = true;
                        work.push(p);
                    }
                }
            }
            let body: Vec<usize> = tree.order.iter().copied().filter(|&b| in_loop[b]).collect();
            loops.push((header, body, in_loop));
        }
        // Process innermost loops first so hoisted invariants can cascade out
        // through enclosing loops.
        loops.sort_by_key(|(_, body, _)| body.len());

        let effects = self.effects();
        let every = passes & FIXED != 0 && !self.stores_to_buffers();
        let mut def_block = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                def_block[i as usize] = b;
            }
        }
        let mut idom = tree.idom;
        let mut any_changed = false;

        for (header, body, in_loop) in loops {
            // Require a single entry predecessor outside the loop.
            let mut outside = tree.preds[header].iter().copied().filter(|&p| !in_loop[p]);
            let Some(pred) = outside.next() else { continue };
            if outside.next().is_some() {
                continue;
            }
            // Check whether `pred` can directly host hoisted ops or needs a
            // dedicated preheader edge block.
            let direct_pre = matches!(self.blocks[pred].term, Some(Term::Br(t)) if t == header);
            let can_split = matches!(self.blocks[pred].term, Some(Term::CondBr(_, t, f)) if t != f && (t == header || f == header));
            if !direct_pre && !can_split {
                continue;
            }

            let mut hoisted: Vec<u32> = Vec::new();
            let mut hoisted_set: Vec<bool> = Vec::new();
            loop {
                let mut round_changed = false;
                for &b in &body {
                    let mut kept = Vec::with_capacity(self.blocks[b].body.len());
                    let orig = std::mem::take(&mut self.blocks[b].body);
                    for i in orig {
                        let inst = &self.insts[i as usize];
                        // Check safety to hoist.
                        let safe = match self.class(&effects, i) {
                            Effect::Pure => match &inst.op {
                                Op::Load(_) => b == header,
                                Op::Bin(Bin::UDiv | Bin::SDiv | Bin::URem, ..)
                                    if self.int_bits(inst.ty).is_some() =>
                                {
                                    b == header
                                }
                                Op::Call(f, args) => {
                                    let fname = self.funcs[*f as usize].name.as_str();
                                    let short = fname.strip_prefix("dx.op.").unwrap_or(fname);
                                    let is_deriv = short.starts_with("unary.")
                                        && args.first().and_then(|&a| self.int_k(a)).is_some_and(|(_, op)| (83..=86).contains(&op));
                                    let is_dims = short.starts_with("getDimensions");
                                    // A constant read through a handle from the view heap only runs
                                    // where the slot holds a constant view; moving it out of a guard
                                    // branch can fault on a buffer descriptor. Bound CBVs have no
                                    // slot-type guard and may move freely.
                                    let is_heap_cbuf = short.starts_with("cbufferLoadLegacy")
                                        && !args.get(1).is_some_and(|&h| self.is_bound_handle(h));
                                    !is_deriv && ((!is_dims && !is_heap_cbuf) || b == header)
                                }
                                _ => true,
                            },
                            Effect::Reads => {
                                // Host tables (t252/t253/t255) are bounds-safe SRVs
                                // anywhere in the loop; other read-only buffer loads
                                // are only hoisted from the loop header itself.
                                self.fixed_read(i, false) || (every && b == header && self.fixed_read(i, true))
                            }
                            _ => false,
                        };
                        if !safe {
                            kept.push(i);
                            continue;
                        }
                        let mut invariant = true;
                        for_each_operand(&inst.op, |v| {
                            if let V::Inst(d) = v {
                                let db = def_block[d as usize];
                                if db == usize::MAX
                                    || (db < in_loop.len() && in_loop[db])
                                    || !dominates(&idom, db, pred)
                                {
                                    invariant = false;
                                }
                            }
                        });
                        if invariant {
                            if hoisted_set.is_empty() {
                                hoisted_set.resize(self.insts.len(), false);
                            }
                            hoisted.push(i);
                            hoisted_set[i as usize] = true;
                            // Tentatively place at `pred` (dominates `header`
                            // and any split preheader) so dependent ops cascade.
                            def_block[i as usize] = pred;
                            round_changed = true;
                        } else {
                            kept.push(i);
                        }
                    }
                    self.blocks[b].body = kept;
                }
                if !round_changed {
                    break;
                }
            }
            if hoisted.is_empty() {
                continue;
            }
            let target = if direct_pre {
                pred
            } else {
                let pre = self.blocks.len();
                self.blocks.push(super::Block {
                    phis: Vec::new(),
                    body: Vec::new(),
                    term: Some(Term::Br(header)),
                });
                if let Some(Term::CondBr(c, t, f)) = self.blocks[pred].term {
                    self.blocks[pred].term = Some(Term::CondBr(
                        c,
                        if t == header { pre } else { t },
                        if f == header { pre } else { f },
                    ));
                }
                for &p in &self.blocks[header].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        for (_, from) in incoming.iter_mut() {
                            if *from == pred {
                                *from = pre;
                            }
                        }
                    }
                }
                idom.push(pred);
                idom[header] = pre;
                for &i in &hoisted {
                    def_block[i as usize] = pre;
                }
                pre
            };
            self.blocks[target].body.extend(hoisted);
            any_changed = true;
        }
        any_changed
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// Whether `h` is a handle created from a static root/binding (`createHandleFromBinding`,
    /// optionally wrapped in `annotateHandle`), not a dynamic view-heap index.
    fn is_bound_handle(&self, mut v: V) -> bool {
        for _ in 0..4 {
            let V::Inst(i) = v else { return false };
            let Op::Call(f, args) = &self.insts[i as usize].op else {
                return false;
            };
            let name = self.funcs[*f as usize].name.as_str();
            if name == "dx.op.createHandleFromBinding" {
                return true;
            }
            if name == "dx.op.annotateHandle"
                && let Some(&inner) = args.get(1)
            {
                v = inner;
                continue;
            }
            return false;
        }
        false
    }

    /// If `v` is the boolean negation `xor(x, true)` or `xor(true, x)` of an `i1`,
    /// returns `Some(x)`.
    fn bool_not(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let inst = &self.insts[i as usize];
        if self.int_bits(inst.ty) != Some(1) {
            return None;
        }
        let Op::Bin(Bin::Xor, a, b) = inst.op else {
            return None;
        };
        if self.int_k(b).is_some_and(|(bits, k)| bits == 1 && k == 1) {
            Some(a)
        } else if self.int_k(a).is_some_and(|(bits, k)| bits == 1 && k == 1) {
            Some(b)
        } else {
            None
        }
    }

    /// A branch on the negation of a condition goes on the condition, its two
    /// ways exchanged: `br (xor c, true), a, b` is `br c, b, a`. One
    /// instruction less where nothing else reads the negation, and avoids the
    /// AMD compiler miscompile on the shadow tile classifier (`9991e29feaa26e3e`)
    /// that lost direct sunlight (VODKA #1158 / larp-amd `5414ec2`).
    fn branch_on_plain_conditions(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(mut c, mut t, mut f)) = self.blocks[b].term else {
                continue;
            };
            if t == f {
                continue;
            }
            let mut plain = false;
            while let Some(x) = self.bool_not(c) {
                c = x;
                std::mem::swap(&mut t, &mut f);
                plain = true;
            }
            if plain {
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
                changed = true;
            }
        }
        changed
    }

    /// Simplifies the CFG in place by folding identical-target conditional
    /// branches (`CondBr(_, t, t)` -> `Br(t)`), threading empty phi-free
    /// trampolines into phi-free targets, and coalescing single-predecessor
    /// unconditional chains (`a: Br(b)` into `a`) (larpcity/larp#3758).
    fn simplify_cfg(&mut self, reached: Option<Vec<bool>>) -> bool {
        let n = self.blocks.len();
        if n <= 1 {
            return false;
        }
        let mut reached = reached.unwrap_or_else(|| self.reached());
        let mut pred_count = vec![0usize; n];
        for b in 0..n {
            if !reached[b] {
                continue;
            }
            for &s in successors(self.blocks[b].term).iter() {
                pred_count[s] += 1;
            }
        }
        let resolve_opt = |repl: &[Option<V>], v: V| -> V {
            if repl.is_empty() { v } else { resolve(repl, v) }
        };
        let mut repl: Vec<Option<V>> = Vec::new();
        let mut phi_marks = vec![0u32; self.insts.len()];
        let mut phi_gen = 0u32;
        let mut any_changed = false;
        let mut any_phi_replaced = false;

        loop {
            let mut round = false;

            // 1. Fold `CondBr(_, t, t)` -> `Br(t)` when every phi in `t`
            // agrees on a single incoming value for `b`.
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else {
                    continue;
                };
                if t != f {
                    continue;
                }
                let mut can_fold = true;
                for &p in &self.blocks[t].phis {
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        can_fold = false;
                        break;
                    };
                    let mut vals = incoming
                        .iter()
                        .filter(|&&(_, from)| from == b)
                        .map(|&(v, _)| resolve_opt(&repl, v));
                    if let Some(first) = vals.next()
                        && !vals.all(|v| v == first)
                    {
                        can_fold = false;
                        break;
                    }
                }
                if !can_fold {
                    continue;
                }
                for &p in &self.blocks[t].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        let mut kept_one = false;
                        incoming.retain(|&(_, from)| {
                            if from == b {
                                if kept_one {
                                    return false;
                                }
                                kept_one = true;
                            }
                            true
                        });
                    }
                }
                self.blocks[b].term = Some(Term::Br(t));
                pred_count[t] -= 1;
                round = true;
                any_changed = true;
            }

            // 2. Coalesce single-predecessor unconditional fallthrough `a -> b`.
            for a in 0..n {
                if !reached[a] {
                    continue;
                }
                while let Some(Term::Br(b)) = self.blocks[a].term {
                    if b == 0 || b == a || pred_count[b] != 1 {
                        break;
                    }
                    let mut phi_vals: Vec<(u32, V)> = Vec::new();
                    let mut ok = true;
                    if !self.blocks[b].phis.is_empty() {
                        phi_gen += 1;
                        for &pid in &self.blocks[b].phis {
                            phi_marks[pid as usize] = phi_gen;
                        }
                    }
                    for &p in &self.blocks[b].phis {
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            ok = false;
                            break;
                        };
                        let mut from_a = incoming
                            .iter()
                            .filter(|&&(_, from)| from == a)
                            .map(|&(v, _)| resolve_opt(&repl, v));
                        let Some(first) = from_a.next() else {
                            ok = false;
                            break;
                        };
                        if !from_a.all(|v| v == first) {
                            ok = false;
                            break;
                        }
                        if let V::Inst(id) = first {
                            if phi_marks[id as usize] == phi_gen {
                                ok = false;
                                break;
                            }
                            #[cfg(debug_assertions)]
                            debug_assert!(
                                !self.blocks[b].body.contains(&id),
                                "coalesced block {b} phi references instruction {id} in its own body"
                            );
                        }
                        phi_vals.push((p, first));
                    }
                    if !ok {
                        break;
                    }
                    if !phi_vals.is_empty() && repl.is_empty() {
                        repl.resize(self.insts.len(), None);
                    }
                    for (p, v) in phi_vals {
                        repl[p as usize] = Some(v);
                        any_phi_replaced = true;
                    }
                    let b_body = std::mem::take(&mut self.blocks[b].body);
                    let b_term = self.blocks[b].term.take();
                    self.blocks[b].phis.clear();
                    self.blocks[a].body.extend(b_body);
                    self.blocks[a].term = b_term;
                    reached[b] = false;
                    pred_count[b] = 0;

                    let succs = successors(b_term);
                    for (idx, &s) in succs.iter().enumerate() {
                        if succs[..idx].contains(&s) {
                            continue;
                        }
                        for &q in &self.blocks[s].phis {
                            if let Op::Phi(incoming) = &mut self.insts[q as usize].op {
                                for (_, from) in incoming.iter_mut() {
                                    if *from == b {
                                        *from = a;
                                    }
                                }
                            }
                        }
                    }
                    round = true;
                    any_changed = true;
                }
            }

            // 3. Thread jumps through empty phi-free trampolines.
            let mut thread_next = vec![None; n];
            for e in 1..n {
                if reached[e]
                    && self.blocks[e].phis.is_empty()
                    && self.blocks[e].body.is_empty()
                    && let Some(Term::Br(t)) = self.blocks[e].term
                    && t != 0
                    && t != e
                    && self.blocks[t].phis.is_empty()
                {
                    thread_next[e] = Some(t);
                }
            }
            let mut state = vec![0u8; n];
            state[0] = 2;
            let mut dest: Vec<usize> = (0..n).collect();
            let mut stack: Vec<usize> = Vec::new();
            for start in 1..n {
                if state[start] != 0 || thread_next[start].is_none() {
                    state[start] = 2;
                    continue;
                }
                stack.clear();
                let mut cur = start;
                let final_dest = loop {
                    if state[cur] == 2 {
                        break dest[cur];
                    }
                    if state[cur] == 1 {
                        let cyc_start =
                            stack.iter().position(|&b| b == cur).expect("cycle node on stack");
                        let rep = stack[cyc_start..]
                            .iter()
                            .copied()
                            .min_by_key(|&b| (pred_count[b] <= 1, b))
                            .expect("non-empty cycle");
                        if let Some(old_next) = thread_next[rep].take() {
                            self.blocks[rep].term = Some(Term::Br(rep));
                            pred_count[old_next] -= 1;
                            pred_count[rep] += 1;
                            round = true;
                            any_changed = true;
                        }
                        break rep;
                    }
                    if let Some(nxt) = thread_next[cur] {
                        state[cur] = 1;
                        stack.push(cur);
                        cur = nxt;
                    } else {
                        state[cur] = 2;
                        dest[cur] = cur;
                        break cur;
                    }
                };
                for b in stack.drain(..) {
                    state[b] = 2;
                    dest[b] = final_dest;
                }
            }

            let can_single_thread = |arm: usize, target: usize, pred_count: &[usize]| -> bool {
                if arm == target || !reached[target] || pred_count[target] != 1 {
                    return false;
                }
                let mut cur = arm;
                let mut steps = 0usize;
                while cur != target {
                    if pred_count[cur] != 1 || steps >= n {
                        return false;
                    }
                    let Some(nxt) = thread_next[cur] else {
                        return false;
                    };
                    cur = nxt;
                    steps += 1;
                }
                true
            };

            for p in 0..n {
                if !reached[p] || thread_next[p].is_some() {
                    continue;
                }
                match self.blocks[p].term {
                    Some(Term::Br(dst)) => {
                        let ta = dest[dst];
                        if ta != dst {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[dst] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        }
                    }
                    Some(Term::CondBr(c, a, b)) => {
                        let (ta, tb) = (dest[a], dest[b]);
                        if ta == tb && self.blocks[ta].phis.is_empty() {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[a] -= 1;
                            pred_count[b] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        } else if ta != tb {
                            let mut na = a;
                            let mut nb = b;
                            let mut term_changed = false;
                            if a != ta && can_single_thread(a, ta, &pred_count) {
                                na = ta;
                                pred_count[a] -= 1;
                                pred_count[ta] += 1;
                                term_changed = true;
                            }
                            if b != tb && can_single_thread(b, tb, &pred_count) {
                                nb = tb;
                                pred_count[b] -= 1;
                                pred_count[tb] += 1;
                                term_changed = true;
                            }
                            if term_changed {
                                self.blocks[p].term = Some(Term::CondBr(c, na, nb));
                                round = true;
                                any_changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }

            let reap_dead_trampolines = |blocks: &mut [super::Block],
                                         reached: &mut [bool],
                                         pred_count: &mut [usize],
                                         thread_next: &[Option<usize>],
                                         round: &mut bool,
                                         any_changed: &mut bool| {
                let mut dead_q = Vec::new();
                for e in 1..n {
                    if reached[e] && pred_count[e] == 0 && thread_next[e].is_some() {
                        dead_q.push(e);
                    }
                }
                let mut qi = 0;
                while qi < dead_q.len() {
                    let e = dead_q[qi];
                    qi += 1;
                    if !reached[e] {
                        continue;
                    }
                    if let Some(Term::Br(nxt)) = blocks[e].term {
                        reached[e] = false;
                        blocks[e].term = None;
                        pred_count[nxt] -= 1;
                        if reached[nxt] && pred_count[nxt] == 0 && thread_next[nxt].is_some() {
                            dead_q.push(nxt);
                        }
                        *round = true;
                        *any_changed = true;
                    }
                }
            };

            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            for e in 1..n {
                if !reached[e] || thread_next[e].is_none() {
                    continue;
                }
                if let Some(Term::Br(dst)) = self.blocks[e].term {
                    let ta = dest[dst];
                    if ta != dst {
                        self.blocks[e].term = Some(Term::Br(ta));
                        pred_count[dst] -= 1;
                        pred_count[ta] += 1;
                        round = true;
                        any_changed = true;
                    }
                }
            }

            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            if !round {
                break;
            }
        }

        if any_phi_replaced {
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                    self.blocks[b].term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for (b, blk) in blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }

        any_changed
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// Keeps the instructions with an effect, the branch conditions, and what
    /// they read, transitively; empties unreachable blocks and returns
    /// reachability (leaving function/table cleanup to [`Self::optimise`]).
    fn drop_dead_insts(&mut self, effects: &[Effect]) -> Vec<bool> {
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        reached
    }

    /// Retypes `i32` PHI nodes whose only incoming edges and non-PHI uses are
    /// `bitcast f32 <-> i32` (or constant float bit patterns / peer candidates)
    /// directly to `f32`, eliminating loop-edge bitcasts (larpcity/larp#3883).
    fn retype_float_phis(&mut self) -> bool {
        let Some(i32t) = self
            .types
            .iter()
            .position(|t| *t == TypeDef::Int(32))
            .map(|i| Ty(i as u32))
        else {
            return false;
        };
        let Some(f32t) = self
            .types
            .iter()
            .position(|t| *t == TypeDef::Float)
            .map(|i| Ty(i as u32))
        else {
            return false;
        };

        let n_insts = self.insts.len();
        let mut is_cand = vec![false; n_insts];
        let mut init_cands: Vec<u32> = Vec::new();
        for blk in &self.blocks {
            for &p in &blk.phis {
                if self.insts[p as usize].ty == i32t
                    && matches!(&self.insts[p as usize].op, Op::Phi(inc) if !inc.is_empty())
                {
                    is_cand[p as usize] = true;
                    init_cands.push(p);
                }
            }
        }
        if init_cands.is_empty() {
            return false;
        }

        let mut non_phi_users: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut phi_consumers: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut phi_inputs: HashMap<u32, Vec<u32>> = HashMap::new();
        for blk in &self.blocks {
            for &p in &blk.phis {
                if let Op::Phi(inc) = &self.insts[p as usize].op {
                    for &(v, _) in inc {
                        if let V::Inst(src) = v
                            && is_cand[src as usize]
                        {
                            phi_consumers.entry(src).or_default().push(p);
                            if is_cand[p as usize] {
                                phi_inputs.entry(p).or_default().push(src);
                            }
                        }
                    }
                }
            }
            for &id in &blk.body {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(src) = v
                        && is_cand[src as usize]
                    {
                        non_phi_users.entry(src).or_default().push(id);
                    }
                });
            }
        }

        let is_bitcast_f32_to_i32 = |m: &Self, v: V| -> Option<V> {
            let V::Inst(src) = v else { return None };
            match m.insts[src as usize].op {
                Op::Cast(Cast::Bitcast, f_val) if m.type_of(f_val) == f32t => Some(f_val),
                _ => None,
            }
        };
        let is_bitcast_i32_to_f32 = |m: &Self, uid: u32, pid: u32| -> bool {
            matches!(
                m.insts[uid as usize].op,
                Op::Cast(Cast::Bitcast, V::Inst(src)) if src == pid && m.insts[uid as usize].ty == f32t
            )
        };

        for &p in &init_cands {
            let ok = non_phi_users
                .get(&p)
                .is_none_or(|us| us.iter().all(|&u| is_bitcast_i32_to_f32(self, u, p)));
            if !ok {
                is_cand[p as usize] = false;
            }
        }

        let prune = |m: &Self, is_cand: &mut [bool]| {
            let mut work = std::collections::VecDeque::new();
            let mut in_q = vec![false; n_insts];
            for &p in &init_cands {
                if is_cand[p as usize] {
                    work.push_back(p);
                    in_q[p as usize] = true;
                }
            }
            while let Some(p) = work.pop_front() {
                in_q[p as usize] = false;
                if !is_cand[p as usize] {
                    continue;
                }
                let consumers_ok = phi_consumers
                    .get(&p)
                    .is_none_or(|qs| qs.iter().all(|&q| is_cand[q as usize]));
                let inputs_ok = consumers_ok
                    && match &m.insts[p as usize].op {
                        Op::Phi(inc) => inc.iter().all(|&(v, _)| match v {
                            V::Inst(src) => is_cand[src as usize] || is_bitcast_f32_to_i32(m, v).is_some(),
                            V::Const(c) => match m.consts[c as usize].1 {
                                Const::Int(bits) => {
                                    let b32 = bits as u32;
                                    !((b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0)
                                }
                                Const::Undef => true,
                                _ => false,
                            },
                            _ => false,
                        }),
                        _ => false,
                    };
                if !inputs_ok {
                    is_cand[p as usize] = false;
                    for &q in phi_consumers.get(&p).into_iter().flatten() {
                        if is_cand[q as usize] && !in_q[q as usize] {
                            in_q[q as usize] = true;
                            work.push_back(q);
                        }
                    }
                    for &src in phi_inputs.get(&p).into_iter().flatten() {
                        if is_cand[src as usize] && !in_q[src as usize] {
                            in_q[src as usize] = true;
                            work.push_back(src);
                        }
                    }
                }
            }
        };
        prune(self, &mut is_cand);

        let mut reaches_bitcast = vec![false; n_insts];
        let mut rq = std::collections::VecDeque::new();
        for &p in &init_cands {
            if is_cand[p as usize] && !non_phi_users.get(&p).is_none_or(Vec::is_empty) {
                reaches_bitcast[p as usize] = true;
                rq.push_back(p);
            }
        }
        while let Some(q) = rq.pop_front() {
            for &src in phi_inputs.get(&q).into_iter().flatten() {
                if is_cand[src as usize] && !reaches_bitcast[src as usize] {
                    reaches_bitcast[src as usize] = true;
                    rq.push_back(src);
                }
            }
        }
        for &p in &init_cands {
            is_cand[p as usize] &= reaches_bitcast[p as usize];
        }
        prune(self, &mut is_cand);

        let mut cand_list: Vec<u32> = init_cands
            .iter()
            .copied()
            .filter(|&p| is_cand[p as usize])
            .collect();
        if cand_list.is_empty() {
            return false;
        }
        cand_list.sort_unstable();

        let mut repl: Vec<Option<V>> = vec![None; n_insts];
        for &p in &cand_list {
            if let Some(users) = non_phi_users.get(&p) {
                for &u in users {
                    repl[u as usize] = Some(V::Inst(p));
                }
            }
        }
        let mut new_phis: Vec<(u32, Vec<(V, usize)>)> = Vec::with_capacity(cand_list.len());
        for &p in &cand_list {
            let Op::Phi(inc) = self.insts[p as usize].op.clone() else {
                continue;
            };
            let mut next_inc = Vec::with_capacity(inc.len());
            for (v, pred_blk) in inc {
                let mapped = match v {
                    V::Inst(src) if is_cand[src as usize] => V::Inst(src),
                    V::Inst(src) => match self.insts[src as usize].op {
                        Op::Cast(Cast::Bitcast, f_val) => resolve(&repl, f_val),
                        _ => unreachable!(),
                    },
                    V::Const(c) => match self.consts[c as usize].1 {
                        Const::Int(bits) => self.f32(bits as u32),
                        Const::Undef => self.undef(f32t),
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                next_inc.push((mapped, pred_blk));
            }
            new_phis.push((p, next_inc));
        }
        for (p, next_inc) in new_phis {
            self.insts[p as usize].ty = f32t;
            self.insts[p as usize].op = Op::Phi(next_inc);
        }
        for blk in &mut self.blocks {
            blk.body.retain(|&id| repl[id as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let narrow = |ty: Ty| matches!(self.types[ty.0 as usize], TypeDef::Half | TypeDef::Int(16));
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if self.funcs[*f as usize].name != "dx.op.annotateHandle" {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.native_half |= narrow(inst.ty);
                u.int64 |= wide(inst.ty);
                for_each_operand(&inst.op, |v| {
                    let ty = self.type_of(v);
                    u.native_half |= narrow(ty);
                    u.int64 |= wide(ty);
                });
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                let name = self.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                if name.starts_with("wave") || name.starts_with("quad") {
                    u.wave_ops = true;
                } else if name == "createHandleFromHeap" {
                    match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    }
                } else if name.starts_with("atomic") && name.ends_with(".i64") {
                    u.atomic64 = true;
                } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                    u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                        |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                    );
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again.
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }

    /// `x` where `v` is the first lane's read of `x` (larp PR #1635).
    fn first_lane_of(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        match &args[..] {
            &[op, x]
                if self.funcs[*f as usize]
                    .name
                    .starts_with("dx.op.waveReadLaneFirst.")
                    && self.int_k(op) == Some((32, 118)) =>
            {
                Some(x)
            }
            _ => None,
        }
    }

    /// Whether `h` is a handle annotated as a read-only raw buffer (kind 11, no UAV bit).
    fn read_only_raw(&self, h: Option<V>) -> bool {
        let Some(V::Inst(h)) = h else { return false };
        let Op::Call(f, args) = &self.insts[h as usize].op else {
            return false;
        };
        let Some(&V::Const(props)) = args.get(2) else {
            return false;
        };
        let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
            return false;
        };
        self.funcs[*f as usize].name == "dx.op.annotateHandle"
            && fields
                .first()
                .is_some_and(|&k| self.int_k(V::Const(k)) == Some((32, 11)))
    }

    fn wave_uniform(&self) -> Uniform<'_> {
        let n = self.blocks.len();
        let tree = self.dominator_tree();
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        let uni = block_of.iter().map(|&b| b != usize::MAX).collect();
        let mut u = Uniform {
            m: self,
            block_of,
            preds: tree.preds,
            idom: tree.idom,
            loops: Vec::new(),
            parted: Vec::new(),
            uni,
        };
        for &h in &tree.order {
            let latches: Vec<usize> = u.preds[h]
                .iter()
                .copied()
                .filter(|&p| u.dominates(h, p))
                .collect();
            if latches.is_empty() {
                continue;
            }
            let mut body = vec![false; n];
            body[h] = true;
            let mut stack = latches;
            while let Some(x) = stack.pop() {
                if !body[x] {
                    body[x] = true;
                    stack.extend(&u.preds[x]);
                }
            }
            u.loops.push(body);
        }
        u.parted = vec![false; u.loops.len()];
        loop {
            let mut changed = false;
            for i in 0..self.insts.len() {
                if u.uni[i] && !u.op(i as u32) {
                    u.uni[i] = false;
                    changed = true;
                }
            }
            for l in 0..u.loops.len() {
                if !u.parted[l] && (0..n).any(|x| u.loops[l][x] && u.lane_branch(x).is_some()) {
                    u.parted[l] = true;
                    changed = true;
                }
            }
            if !changed {
                return u;
            }
        }
    }

    /// [`FOLD`]: eliminates redundant `waveReadLaneFirst` calls and strips redundant
    /// `NonUniformResourceIndex` flags on provably wave-uniform values (larp PR #1635),
    /// while preserving RDNA 2 pinned `heap_first_lane`/`heap_nonuniform_programs` ops
    /// and `getDimensions` handles (which crash `amdxc64` if stripped).
    fn fold_uniform_wave_reads(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let mut size_handles = vec![false; self.insts.len()];
        for inst in &self.insts {
            if let Op::Call(f, args) = &inst.op
                && self.funcs[*f as usize].name.starts_with("dx.op.getDimensions")
                && let Some(&V::Inst(h)) = args.get(1)
            {
                let h = h as usize;
                size_handles[h] = true;
                if let Op::Call(af, aargs) = &self.insts[h].op
                    && self.funcs[*af as usize].name == "dx.op.annotateHandle"
                    && let Some(&V::Inst(raw)) = aargs.get(1)
                {
                    size_handles[raw as usize] = true;
                }
            }
        }
        let (repl, heap) = {
            let u = self.wave_uniform();
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut heap = Vec::new();
            for (i, &b) in u.block_of.iter().enumerate() {
                let Op::Call(f, args) = &self.insts[i].op else {
                    continue;
                };
                if b == usize::MAX {
                    continue;
                }
                if let Some(x) = self.first_lane_of(V::Inst(i as u32))
                    && !self.pinned_wave_reads.contains(&(i as u32))
                    && u.is_u(x, b)
                {
                    repl[i] = Some(x);
                } else if self.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
                    && !size_handles[i]
                    && !self.pinned_nonuniform_handles.contains(&(i as u32))
                    && let &[_, index, _, per_lane] = &args[..]
                    && self.int_k(per_lane) == Some((1, 1))
                    && u.is_u(index, b)
                {
                    heap.push(i);
                }
            }
            (repl, heap)
        };
        let no = self.bool(false);
        for &i in &heap {
            if let Op::Call(_, args) = &mut self.insts[i].op {
                args[3] = no;
            }
        }
        if repl.iter().all(Option::is_none) {
            return !heap.is_empty();
        }
        let (blocks, insts) = (&mut self.blocks, &mut self.insts);
        for blk in blocks.iter_mut() {
            blk.body.retain(|&i| repl[i as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        for blk in blocks.iter() {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }
}

/// [`FOLD`]: which values hold one uniform value across every lane of the host wave
/// where a wave operation reads them (larp PR #1635).
struct Uniform<'a> {
    m: &'a Module,
    block_of: Vec<usize>,
    preds: Vec<Vec<usize>>,
    idom: Vec<usize>,
    loops: Vec<Vec<bool>>,
    parted: Vec<bool>,
    uni: Vec<bool>,
}

impl Uniform<'_> {
    fn dominates(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            if b == 0 || self.idom[b] == usize::MAX {
                return false;
            }
            b = self.idom[b];
        }
    }

    fn is_u(&self, v: V, at: usize) -> bool {
        let V::Inst(i) = v else { return true };
        let b = self.block_of[i as usize];
        self.uni[i as usize]
            && !(self.loops.iter().zip(&self.parted)).any(|(l, &p)| p && l[b] && !l[at])
    }

    fn lane_branch(&self, x: usize) -> Option<(usize, usize)> {
        match self.m.blocks[x].term {
            Some(Term::CondBr(c, t, f)) if t != f && !self.is_u(c, x) => Some((t, f)),
            _ => None,
        }
    }

    fn op(&self, i: u32) -> bool {
        let at = self.block_of[i as usize];
        let u = |v: V| self.is_u(v, at);
        match &self.m.insts[i as usize].op {
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) => u(*a) && u(*b),
            Op::Cast(_, v) | Op::Extract(v, _) => u(*v),
            Op::Select(c, t, f) => {
                u(*t)
                    && u(*f)
                    && (u(*c)
                        || self.m.first_lane_of(*t) == Some(*f)
                        || self.m.first_lane_of(*f) == Some(*t))
            }
            Op::Phi(incoming) => self.join(at, incoming),
            Op::Call(f, args) => {
                let name = self.m.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                let arg = |n: usize| args.get(n).is_some_and(|&a| u(a));
                if [
                    "groupId.",
                    "waveReadLaneFirst.",
                    "waveActiveAllEqual.",
                    "waveActiveOp.",
                    "waveActiveBit.",
                ]
                .iter()
                .any(|p| name.starts_with(p))
                    || matches!(name, "waveAnyTrue" | "waveAllTrue" | "waveActiveBallot")
                {
                    true
                } else if name == "createHandleFromBinding" || name.starts_with("cbufferLoadLegacy.") {
                    arg(1) && arg(2)
                } else if name == "createHandleFromHeap" || name == "annotateHandle" {
                    arg(1)
                } else if name.starts_with("waveReadLaneAt.") {
                    arg(2)
                } else if name.starts_with("rawBufferLoad.") {
                    self.m.read_only_raw(args.get(1).copied()) && arg(1) && arg(2)
                } else if [
                    "unary.",
                    "unaryBits.",
                    "binary.",
                    "tertiary.",
                    "isSpecialFloat.",
                    "dot",
                ]
                .iter()
                .any(|p| name.starts_with(p))
                {
                    args.iter().all(|&a| u(a))
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn join(&self, b: usize, incoming: &[(V, usize)]) -> bool {
        if b == 0
            || !incoming
                .iter()
                .all(|&(v, p)| self.idom[p] != usize::MAX && self.is_u(v, p))
        {
            return false;
        }
        let n = self.m.blocks.len();
        let mut seen = vec![false; n];
        let mut leaves = vec![false; n];
        let mut region = Vec::new();
        for &(_, pred) in incoming {
            let stop = if self.dominates(b, pred) {
                b
            } else {
                self.idom[b]
            };
            for &x in &region {
                seen[x] = false;
                leaves[x] = false;
            }
            region.clear();
            region.push(pred);
            seen[pred] = true;
            let mut stack = vec![pred];
            while let Some(x) = stack.pop() {
                if x == stop {
                    continue;
                }
                if x == 0 {
                    return false;
                }
                for &p in &self.preds[x] {
                    if !seen[p] {
                        seen[p] = true;
                        region.push(p);
                        stack.push(p);
                    }
                }
            }
            let mut more = true;
            while more {
                more = false;
                for &x in &region {
                    if x == pred || x == stop || leaves[x] {
                        continue;
                    }
                    let out = successors(self.m.blocks[x].term).iter().any(|&s| {
                        !seen[s]
                            || (stop == b && s == stop)
                            || (s != pred && s != stop && leaves[s])
                    });
                    if out {
                        leaves[x] = true;
                        more = true;
                    }
                }
            }
            for &x in &region {
                let Some((t, f)) = self.lane_branch(x) else {
                    continue;
                };
                if x == pred
                    || x == stop
                    || !seen[t]
                    || !seen[f]
                    || (stop == b && (t == stop || f == stop))
                    || leaves[t]
                    || leaves[f]
                {
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod wave_uniform_tests {
    use super::*;

    fn dx_call(m: &mut Module, b: usize, name: &str, attr: Attr, ret: Ty, code: u32, args: &[V]) -> V {
        let i32t = m.int(32);
        let mut params = vec![i32t];
        params.extend(args.iter().map(|&a| m.type_of(a)));
        let fty = m.func_ty(ret, params);
        m.ptr(fty);
        let f = m.function(&format!("dx.op.{name}"), fty, Some(attr), false);
        let mut all = vec![m.i32(code)];
        all.extend_from_slice(args);
        m.call(b, f, all)
    }

    #[test]
    fn fold_uniform_wave_reads_folds_uniform_and_preserves_pinned_and_get_dimensions() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i32t]);
        let dim_ty = m.named_struct("dx.types.Dimensions", vec![i32t; 4]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();

        let z = m.i32(0);
        let gid = dx_call(&mut m, b, "groupId.i32", Attr::ReadNone, i32t, 94, &[z]);
        let tid = dx_call(&mut m, b, "threadId.i32", Attr::ReadNone, i32t, 93, &[z]);

        let unpinned_first = dx_call(&mut m, b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[gid]);
        let pinned_first = dx_call(&mut m, b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[gid]);
        m.pin_wave_read(pinned_first);
        let lane_first = dx_call(&mut m, b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);

        let no = m.bool(false);
        let yes = m.bool(true);
        let h_fold = dx_call(&mut m, b, "createHandleFromHeap", Attr::ReadNone, handle_ty, 218, &[gid, no, yes]);
        let h_pinned = dx_call(&mut m, b, "createHandleFromHeap", Attr::ReadNone, handle_ty, 218, &[gid, no, yes]);
        m.pin_nonuniform_handle(h_pinned);
        let h_dims = dx_call(&mut m, b, "createHandleFromHeap", Attr::ReadNone, handle_ty, 218, &[gid, no, yes]);
        let dims = dx_call(&mut m, b, "getDimensions", Attr::ReadOnly, dim_ty, 72, &[h_dims, z]);
        let dim0 = m.extract(b, dims, 0);

        let sum1 = m.bin(b, Bin::Add, unpinned_first, pinned_first);
        let sum2 = m.bin(b, Bin::Add, sum1, lane_first);
        let sum3 = m.bin(b, Bin::Add, sum2, dim0);
        dx_call(&mut m, b, "bufferStore.i32", Attr::NoUnwind, void, 69, &[h_fold, sum3]);
        dx_call(&mut m, b, "bufferStore.i32", Attr::NoUnwind, void, 69, &[h_pinned, sum3]);
        m.terminate(b, Term::Ret);

        assert!(m.fold_uniform_wave_reads());
        let first_calls = m.blocks[b]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32"))
            .count();
        assert_eq!(first_calls, 2);

        let is_nonuniform = |h: V| {
            let V::Inst(i) = h else { unreachable!() };
            let Op::Call(_, args) = &m.insts[i as usize].op else { unreachable!() };
            m.int_k(args[3]) == Some((1, 1))
        };
        assert!(!is_nonuniform(h_fold), "uniform heap handle should lose non-uniform flag");
        assert!(is_nonuniform(h_pinned), "pinned RDNA 2 handle must stay non-uniform");
        assert!(is_nonuniform(h_dims), "getDimensions handle must stay non-uniform");
    }

    #[test]
    fn packed_pair_shift_and_trunc_folds() {
        let mut m = Module::default();
        let void = m.void();
        let i16t = m.int(16);
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();

        let z = m.i32(0);
        let a = dx_call(&mut m, b, "threadId.i32", Attr::ReadNone, i32t, 93, &[z]);
        let b_in = dx_call(&mut m, b, "groupId.i32", Attr::ReadNone, i32t, 94, &[z]);
        let lo16 = m.cast(b, Cast::Trunc, a, i16t);
        let hi16 = m.cast(b, Cast::Trunc, b_in, i16t);
        let lo = m.cast(b, Cast::ZExt, lo16, i32t);
        let hi = m.cast(b, Cast::ZExt, hi16, i32t);
        let k16 = m.i32(16);
        let hi_sh = m.bin(b, Bin::Shl, hi, k16);
        let packed = m.bin(b, Bin::Or, lo, hi_sh);

        let out_lo = m.cast(b, Cast::Trunc, packed, i16t);
        let out_hi32 = m.bin(b, Bin::LShr, packed, k16);
        let out_hi = m.cast(b, Cast::Trunc, out_hi32, i16t);
        let z_lo = m.cast(b, Cast::ZExt, out_lo, i32t);
        let z_hi = m.cast(b, Cast::ZExt, out_hi, i32t);
        let sum = m.bin(b, Bin::Add, z_lo, z_hi);
        dx_call(&mut m, b, "bufferStore.i32", Attr::NoUnwind, void, 69, &[z, sum]);
        m.terminate(b, Term::Ret);

        m.optimise(ALL);
        let has_pack_ops = m.blocks[b]
            .body
            .iter()
            .any(|&i| matches!(m.insts[i as usize].op, Op::Bin(Bin::Shl | Bin::Or | Bin::LShr, _, _)));
        assert!(!has_pack_ops, "packed pair shift/or/lshr should fold away");
    }
}
