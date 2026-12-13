class Spec
  def initialize
    @ops = [1, "x"]
    @mix = { a: 1, b: "x" }
  end

  def width(spec)
    0
  end

  def run
    width([:lda, "x"])
    width({ a: 1 })
  end
end

Spec.new.run
