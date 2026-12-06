class Alias
  def initialize
    @t = [nil, 5]
  end

  def run
    before = @t[0]
    @t[0] ||= [1]
    p before, @t[0]
    s = [nil, 0] #: [Array[Integer]?, Integer]
    2.times do |i|
      seen = s[0]
      s[0] ||= [i]
      p seen, s[0]
    end
  end
end
Alias.new.run
