class Peer
  def ==(other)
    other << 42
    true
  end
end

class FrozenEscapes
  ROWS = [[1, 2].freeze, [3].freeze].freeze
  SIZES = [2, 8].freeze

  def puts(a)
    a << 7
  end

  def run(i)
    r = ROWS[i]
    r << 7 if r
    s = ROWS.first
    s << 9 if s
    y = SIZES.each { |v| v }
    y << 4
    ROWS.reverse[0] << 9
    ROWS.dup[0] << 8
    Peer.new == SIZES
    puts(SIZES)
    ROWS.each { |row| row << 1 }
    ROWS.each { |row| keep(row) }
    ROWS.map { |row| row }
  end

  def keep(a)
    p a
  end
end

# Names the defs above, so their errors stay errors.
[:run, :keep].size
