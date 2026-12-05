class LcdMode
  MODE = { hblank: 0, vblank: 1, oam_scan: 2, drawing: 3 }.freeze
  LCDC = { bg_enable: 0, lcd_enable: 7 }.freeze

  def initialize
    @mode = MODE[:oam_scan]
    @lcdc = 0x91
  end

  def step
    case @mode
    when MODE[:oam_scan] then @mode = MODE[:drawing]
    when MODE[:drawing] then @mode = MODE[:hblank]
    when MODE[:hblank] then @mode = MODE[:vblank] + 1
    end
    @mode
  end

  def enabled? = @lcdc[LCDC[:lcd_enable]] == 1

  def missing = MODE[:stat]
end

lcd = LcdMode.new
p lcd.step, lcd.step, lcd.step
p lcd.enabled?
p lcd.missing

class HashGauge
  SCALE = { half: 0.5, one: 1.0, neg: -2.5 }.freeze
  FLAGS = { on: true, off: false }.freeze
  DUP = { a: 2, b: -3 }.freeze
  PLAIN = { a: 7 }
  FROZEN = { a: 8 }.freeze

  class Reader
    def scale = SCALE[:half] + SCALE[:neg]
    def flag = FLAGS[:on] && !FLAGS[:off]
  end

  def dup = DUP[:a] + DUP[:b]
  def keyed(k) = DUP[k]
  def plain = PLAIN[:a]
  def write
    FROZEN[:a] = 9
    "written"
  rescue FrozenError => e
    e.class.name
  end
end

class HashOther
  DUP = { a: 100 }.freeze
  def dup = DUP[:a]
end

g = HashGauge.new
p HashGauge::SCALE[:one], HashGauge::FLAGS[:off], HashGauge::DUP[:a]
p HashGauge::Reader.new.scale, HashGauge::Reader.new.flag
p g.dup, g.keyed(:b), g.keyed(:zz), g.plain
p g.write
p HashOther.new.dup, HashOther::DUP[:a]

class NestedFirst
  class Error < StandardError; end

  class Helper
    attr_reader :size
    def twice(x) = x * 2
  end

  LIMIT = 6
  MODE = { a: 11 }.freeze
  BUF = Array.new(2, 0)

  def limit = LIMIT
  def mode = MODE[:a]
  def buf = BUF.size
end

n = NestedFirst.new
p n.limit, n.mode, n.buf, NestedFirst::Helper.new.twice(4)
