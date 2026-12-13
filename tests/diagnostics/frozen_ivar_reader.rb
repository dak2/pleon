class FrozenIvarReader
  attr_reader :shown

  def initialize
    @shown = []
  end

  def run
    @shown = [1].freeze
  end
end

[:run].size
