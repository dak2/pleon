class FrozenWrites
  MODE = { a: 1 }.freeze
  ROWS = [[1, 2].freeze].freeze
  SIZES = [2, 8].freeze

  def run
    MODE[:b] = 2
    SIZES << 1
    ROWS[0] << 3
    alias_ = SIZES
    keep(SIZES)
    ROWS.each { |r| p r }
    p alias_
  end

  def keep(a)
    p a
  end

  def leak = SIZES
end

# Names the defs above, so their errors stay errors.
[:run, :leak].size
