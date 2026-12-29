//! Yes-or-no answers, packed so that well guessed ones cost almost nothing.

/// How likely "yes" is. Two guesses learn at different speeds and are averaged.
#[derive(Clone, Copy)]
pub struct Chance {
    quick: u16,
    slow: u16,
    seen: u8,
}

impl Default for Chance {
    fn default() -> Self {
        Chance { quick: 1 << 15, slow: 1 << 15, seen: 0 }
    }
}

impl Chance {
    /// Starts from what was learned from other films, but still quick to change its mind.
    pub fn from_learned(p: u8) -> Self {
        let v = (p as u16) << 8 | 128;
        Chance { quick: v, slow: v, seen: 5 }
    }
    /// The slower guess, for making the learned list.
    pub fn settled(&self) -> Option<u16> {
        (self.seen >= 12).then_some(self.slow)
    }
    /// 1 to 32767 out of 32768.
    #[inline]
    pub fn yes(&self) -> u32 {
        (((self.quick as u32 + self.slow as u32) >> 2) & 0x7fff).clamp(48, 32768 - 48)
    }
    #[inline]
    fn learn(&mut self, yes: bool) {
        let n = self.seen as u32;
        let (a, b) = ((2 + n / 3).min(4), (2 + n / 4).min(7));
        if yes {
            self.quick += (65535 - self.quick) >> a;
            self.slow += (65535 - self.slow) >> b;
        } else {
            self.quick -= self.quick >> a;
            self.slow -= self.slow >> b;
        }
        if self.seen < 24 {
            self.seen += 1;
        }
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    code: u32,
    range: u32,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        let mut r = Reader { data, at: 0, code: 0, range: u32::MAX };
        for _ in 0..4 {
            r.code = r.code << 8 | r.next();
        }
        r
    }
    /// After the end it reads zeros, so a cut-off file cannot stop the player.
    #[inline]
    fn next(&mut self) -> u32 {
        let b = self.data.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        b as u32
    }
    /// True when far more has been read than there is: the file is damaged.
    pub fn ran_out(&self) -> bool {
        self.at > self.data.len() + 8
    }
    #[inline]
    pub fn bit(&mut self, c: &mut Chance) -> bool {
        let bound = (self.range >> 15) * c.yes();
        let yes = self.code < bound;
        if yes {
            self.range = bound;
        } else {
            self.code -= bound;
            self.range -= bound;
        }
        c.learn(yes);
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.code = self.code << 8 | self.next();
        }
        yes
    }
    pub fn raw(&mut self, n: u32) -> u32 {
        let mut v = 0;
        for _ in 0..n {
            self.range >>= 1;
            let yes = self.code >= self.range;
            if yes {
                self.code -= self.range;
            }
            v = v << 1 | yes as u32;
            while self.range < 1 << 24 {
                self.range <<= 8;
                self.code = self.code << 8 | self.next();
            }
        }
        v
    }
}

/// Somewhere to put answers: into a file, or just adding up what they would cost.
pub trait Sink {
    fn bit(&mut self, c: usize, yes: bool);
    fn raw(&mut self, v: u32, n: u32);
}

pub struct Writer<'a> {
    pub chances: &'a mut [Chance],
    out: Vec<u8>,
    low: u64,
    range: u32,
    held: u8,
    waiting: u64,
}

impl<'a> Writer<'a> {
    pub fn new(chances: &'a mut [Chance]) -> Self {
        Writer { chances, out: Vec::new(), low: 0, range: u32::MAX, held: 0, waiting: 1 }
    }
    fn shift(&mut self) {
        if self.low < 0xff00_0000 || self.low > 0xffff_ffff {
            let carry = (self.low >> 32) as u8;
            let mut b = self.held;
            while self.waiting > 0 {
                self.out.push(b.wrapping_add(carry));
                b = 0xff;
                self.waiting -= 1;
            }
            self.held = (self.low >> 24) as u8;
        }
        self.waiting += 1;
        self.low = (self.low & 0x00ff_ffff) << 8;
    }
    fn settle(&mut self) {
        while self.range < 1 << 24 {
            self.range <<= 8;
            self.shift();
        }
    }
    pub fn finish(mut self) -> Vec<u8> {
        for _ in 0..5 {
            self.shift();
        }
        self.out.remove(0); // the first byte is always 0
        while self.out.last() == Some(&0) {
            self.out.pop(); // the reader takes zeros after the end
        }
        self.out
    }
}

impl Sink for Writer<'_> {
    #[inline]
    fn bit(&mut self, c: usize, yes: bool) {
        let c = &mut self.chances[c];
        let bound = (self.range >> 15) * c.yes();
        if yes {
            self.range = bound;
        } else {
            self.low += bound as u64;
            self.range -= bound;
        }
        c.learn(yes);
        self.settle();
    }
    fn raw(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.range >>= 1;
            if v >> i & 1 != 0 {
                self.low += self.range as u64;
            }
            self.settle();
        }
    }
}

/// Adds up costs in 1/256 of a bit, without learning.
pub struct Counter<'a> {
    pub chances: &'a [Chance],
    pub cost: u64,
}

fn costs() -> &'static [u16; 1025] {
    static T: std::sync::OnceLock<[u16; 1025]> = std::sync::OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| (-((i.max(1) as f64 / 1024.0).log2()) * 256.0) as u16))
}

#[inline]
pub fn cost(c: &Chance, yes: bool) -> u32 {
    let p = if yes { c.yes() } else { 32768 - c.yes() };
    costs()[(p >> 5) as usize] as u32
}

impl Sink for Counter<'_> {
    #[inline]
    fn bit(&mut self, c: usize, yes: bool) {
        self.cost += cost(&self.chances[c], yes) as u64;
    }
    #[inline]
    fn raw(&mut self, _: u32, n: u32) {
        self.cost += n as u64 * 256;
    }
}
