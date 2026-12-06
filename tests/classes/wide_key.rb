class WideKey
  MODES = { a: [:x, :y], b: [:z, nil] }
  def self.look(v)
    m = MODES[v]
    p m
    p [:a, :c].include?(v)
    p MODES.key?(v)
  end
end
WideKey.look(:a)
WideKey.look(3)
WideKey.look(nil)
WideKey.look(:q)
