class FrozenTuple
  PAIR = [1, :a].freeze

  def run
    PAIR[0] = 2
  end
end

[:run].size
