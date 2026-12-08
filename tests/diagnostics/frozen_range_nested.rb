class FrozenRange
  ROWS = [[1, 2].freeze, [3, 4].freeze].freeze

  def run
    rows = ROWS[0..0]
    rows[0] << 3
  end
end

[:run].size
