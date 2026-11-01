require_relative "require/beast"

class Wolf < Beast
  def initialize(name, pack)
    @pack = pack
    super(name)
  end

  def sound
    "awoo"
  end

  def intro
    super + " (pack of #{@pack})"
  end
end

beasts = [Beast.new("cat"), Wolf.new("grey", 5)] #: Array[Beast]
beasts.each { |b| puts b.intro }
