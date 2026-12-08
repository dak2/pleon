class FrozenIvar
  def initialize
    @lut = []
    @rows = []
  end

  def setup
    entries = {}
    @lut = (0..5).map do |i|
      entries[i & 1] ||= [i, [i]]
    end.freeze
    @rows = [[1, 2], [3, 4]].freeze
    entries.each_value { |e| e[1] << 7 }
  end

  def run
    setup
    a, b = @lut[2]
    p a
    p b
    @lut[3][1] << 9
    t = @lut
    p t.size
    @lut.each { |x, ys| p [x, ys] }
    @rows.first << 5
    p @rows
  end
end
FrozenIvar.new.run
