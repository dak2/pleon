class FreezePosition
  def self.keep(a)
    a << 99
    a
  end

  MODE = { a: [1, 2].freeze }.freeze
  X = [[1, 2].freeze.push(3), FreezePosition.keep([5].freeze)].freeze
  Y = [1, 2].map { |v| t = [v].freeze; t << 7; t.size }.freeze
end
