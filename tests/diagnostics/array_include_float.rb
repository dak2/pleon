class IncludeFloat
  def self.go(v)
    p [1, 2].include?(v)
  end
end
IncludeFloat.go(1.0)
IncludeFloat.go(2)
IncludeFloat.go(2.5)
