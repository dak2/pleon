class FrozenNested
  WAVE_DUTY = [[0, 0, 0, 1].freeze, [1, 0, 0, 1].freeze].freeze
  PAIRS = [[1, "a"], [2, "b"]].freeze
  EMPTY = [].freeze
  NAME = "abc".freeze
  PATH = ["x", "y"].join("/").freeze
  MERGED = { a: 1 }.merge({ b: 2 }).freeze
  ROWS = [[1, 2].freeze, [3].freeze].freeze

  def take(s)
    puts s
  end

  def run(x, y)
    p WAVE_DUTY[x][y]
    WAVE_DUTY.each do |row|
      row.each { |v| print v }
      print "\n"
    end
    WAVE_DUTY.each_with_index { |row, i| p row.sum + i }
    p WAVE_DUTY.map { |row| row.size }
    p ROWS.sum { |r| r.sum }
    PAIRS.each { |pr| p pr[1] }
    p EMPTY.size
    puts NAME + "d"
    s = NAME
    take(s)
    take(PATH)
    p MERGED
    r = ROWS[x]
    p r.size if r
    q = ROWS.first
    p q if q
    puts ROWS.inspect
    p ROWS == [[1, 2], [3]]
    flat = ROWS.map { |a| a.size }
    flat << 0
    p flat
  end
end

FrozenNested.new.run(ARGV.size, 1)
